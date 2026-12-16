//! Offline TUF target verification, not a complete stateful TUF updater.
//! Checkpoints are trusted caller state, not signed attestations. The attempt API retains
//! authenticated metadata progress on later failures, but only returns it when the call completes.
//! The legacy verify_target API drops error progress. See the README for update-state limits.
#![doc = include_str!("../README.md")]

extern crate vesper_crypto_sys;

#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod binding;
pub mod network;

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tough::{
    IntoVec, RepositoryLoader, TargetName,
    schema::{Root, Signed, Snapshot, Targets, Timestamp},
};
use url::Url;

// Status codes returned by `@vesper/loom-tuf`.
const BOUND_OK: u64 = 0;
const BOUND_INVALID_JSON: u64 = 1;
const BOUND_TRAVERSAL_LIMIT: u64 = 2;
const BOUND_COLLECTION_LIMIT: u64 = 3;

const GRAPH_OK: u64 = 0;
const GRAPH_BUDGET: u64 = 1;

const QUORUM_OK: u64 = 0;
const QUORUM_INVALID_THRESHOLD: u64 = 2;
const QUORUM_BAD_INPUT: u64 = 3;
const QUORUM_DUPLICATE_KEYID: u64 = 4;

// Key kinds of the role quorum (match `@vesper/loom-tuf`).
const KEY_KIND_ED25519: u64 = 1;
const KEY_KIND_ECDSA_P256: u64 = 2;
const KEY_KIND_RSA_PSS_SHA256: u64 = 3;

/// Length of a TUF key id (SHA-256 of the canonical key).
pub const KEYID_LEN: usize = 32;

/// Checkpoint `State::schema_version` written and accepted (`SCHEMA_V2` of `@vesper/loom-tuf`).
const CHECKPOINT_SCHEMA_VERSION: u32 = 2;
/// Longest accepted `repository_id`, in bytes.
const MAX_REPOSITORY_ID_BYTES: usize = 256;

// TUF role names, `_type` tags and metadata filenames.
const TARGETS_ROLE: &str = "targets";
const SNAPSHOT_TYPE: &str = "snapshot";
const METADATA_EXTENSION: &str = "json";
const ROOT_METADATA: &str = "root.json";
const TIMESTAMP_METADATA: &str = "timestamp.json";
const SNAPSHOT_METADATA: &str = "snapshot.json";
const TARGETS_METADATA: &str = "targets.json";
/// Joins a version to a metadata filename (`VERSION.FILENAME`, as consistent snapshots
/// and versioned roots name their files).
const VERSION_SEPARATOR: char = '.';
/// `tough`'s datastore file holding its latest known (clock) time.
const TOUGH_CLOCK_SAMPLE: &str = "latest_known_time.json";

// Private staging directories of one verification.
const STAGING_METADATA_DIR: &str = "metadata";
const STAGING_TARGETS_DIR: &str = "targets";
const STAGING_DATASTORE_DIR: &str = "state";

/// Capacity multiplier when a fixed stack buffer spills to the heap or a heap buffer regrows.
const SPILL_GROWTH: usize = 2;

/// `VERSION.FILENAME`, the name of a versioned metadata file.
fn versioned_name(version: impl std::fmt::Display, name: &str) -> String {
    format!("{version}{VERSION_SEPARATOR}{name}")
}

/// `ROLE.json`, the snapshot `meta` key and filename of a role.
fn role_metadata_name(role: &str) -> String {
    format!("{role}.{METADATA_EXTENSION}")
}

#[cfg(unix)]
pub mod state;
#[cfg(unix)]
pub mod updater;

/// Local verification request. `repository_id` is a stable, caller-configured registry identity.
pub struct LocalRequest {
    pub repository_id: String,
    pub bootstrap_root: Vec<u8>,
    pub metadata_dir: PathBuf,
    pub targets_dir: PathBuf,
    /// Canonical ASCII relative path using letters, digits, and `/._~+@-` only.
    pub target_name: String,
    pub previous: Option<Checkpoint>,
    pub limits: Limits,
}

/// Resource ceilings apply independently of signed metadata lengths.
#[derive(Debug, Clone)]
pub struct Limits {
    pub metadata_file_bytes: u64,
    pub metadata_total_bytes: u64,
    pub target_bytes: u64,
    pub targets_total_bytes: u64,
    pub files: usize,
    pub directory_depth: usize,
    pub json_depth: usize,
    pub roles: usize,
    pub root_updates: usize,
    pub checkpoint_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            metadata_file_bytes: 4 * 1024 * 1024,
            metadata_total_bytes: 32 * 1024 * 1024,
            target_bytes: 64 * 1024 * 1024,
            targets_total_bytes: 256 * 1024 * 1024,
            files: 4096,
            directory_depth: 32,
            json_depth: 32,
            roles: 256,
            root_updates: 64,
            checkpoint_bytes: 16 * 1024 * 1024,
        }
    }
}

/// An opaque rollback checkpoint. Protect this against tampering, deletion, and rewind.
#[derive(Debug, Clone)]
pub struct Checkpoint {
    state: State,
    checksum: String,
}

#[cfg(test)]
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckpointWire {
    state: State,
    checksum: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    schema_version: u32,
    repository_id: String,
    bootstrap_sha256: String,
    roots: Vec<Vec<u8>>,
    timestamp_version: u64,
    snapshot_version: u64,
    role_versions: BTreeMap<String, u64>,
    verified_at: String,
}

const CK_OUT_SCHEMA_VER: usize = 0;
const CK_OUT_REPO_START: usize = 1;
const CK_OUT_REPO_END: usize = 2;
const CK_OUT_BOOT_START: usize = 3;
const CK_OUT_BOOT_END: usize = 4;
const CK_OUT_TS_VER: usize = 5;
const CK_OUT_SNAP_VER: usize = 6;
const CK_OUT_VER_AT_START: usize = 7;
const CK_OUT_VER_AT_END: usize = 8;
const CK_OUT_CSUM_START: usize = 9;
const CK_OUT_CSUM_END: usize = 10;
const CK_OUT_ROOT_COUNT: usize = 11;
const CK_OUT_ROLE_COUNT: usize = 12;
const CK_OUT_LEN: usize = 13;

const CK_ERR_OK: u64 = 0;
const CK_ERR_CAPACITY: u64 = 2;

const CK_STACK_ROOTS_FLAT: usize = 8192;
const CK_STACK_ROOTS_MAX: usize = 16;
const CK_STACK_ROLES_MAX: usize = 32;
/// Words of one role-name span: its start and end offsets.
const CK_ROLE_SPAN_WORDS: usize = 2;

impl Checkpoint {
    /// Decode only the bounded wire structure. Authenticity/identity/floors are checked by verify_target.
    pub fn from_json(bytes: &[u8], limits: &Limits) -> Result<Self, TufError> {
        if bytes.len() > limits.checkpoint_bytes {
            return fail("checkpoint exceeds limit");
        }
        let mut decoded = Vec::new();
        let mut scan = Vec::new();
        let (source, strings) = if bytes.contains(&b'\\') {
            if !binding::tuf_checkpoint_strings(bytes, &mut decoded, &mut scan) {
                return fail("invalid checkpoint: malformed string");
            }
            (scan.as_slice(), decoded.as_slice())
        } else {
            (bytes, bytes)
        };
        let mut out = [0u64; CK_OUT_LEN];
        let mut stack_roots = [0u8; CK_STACK_ROOTS_FLAT];
        let mut stack_root_lens = [0u64; CK_STACK_ROOTS_MAX];
        let mut stack_role_spans = [0u64; CK_STACK_ROLES_MAX * CK_ROLE_SPAN_WORDS];
        let mut stack_role_vers = [0u64; CK_STACK_ROLES_MAX];

        let mut heap_roots = Vec::new();
        let mut heap_root_lens = Vec::new();
        let mut heap_role_spans = Vec::new();
        let mut heap_role_vers = Vec::new();

        let rc = binding::tuf_parse_checkpoint_json(
            source,
            &mut out,
            &mut stack_roots,
            &mut stack_root_lens,
            &mut stack_role_spans,
            &mut stack_role_vers,
        );
        let (roots_flat, root_lens, role_spans, role_vers) = if rc == CK_ERR_CAPACITY {
            let mut roots_cap = bytes.len().max(CK_STACK_ROOTS_FLAT * SPILL_GROWTH);
            let mut rcnt_cap = CK_STACK_ROOTS_MAX * SPILL_GROWTH;
            let mut role_cap = CK_STACK_ROLES_MAX * SPILL_GROWTH;
            loop {
                heap_roots.resize(roots_cap, 0);
                heap_root_lens.resize(rcnt_cap, 0);
                heap_role_spans.resize(role_cap * CK_ROLE_SPAN_WORDS, 0);
                heap_role_vers.resize(role_cap, 0);
                let retry_rc = binding::tuf_parse_checkpoint_json(
                    source,
                    &mut out,
                    &mut heap_roots,
                    &mut heap_root_lens,
                    &mut heap_role_spans,
                    &mut heap_role_vers,
                );
                if retry_rc == CK_ERR_OK {
                    break (
                        heap_roots.as_slice(),
                        heap_root_lens.as_slice(),
                        heap_role_spans.as_slice(),
                        heap_role_vers.as_slice(),
                    );
                }
                if retry_rc != CK_ERR_CAPACITY {
                    return Err(TufError("invalid checkpoint: malformed JSON".into()));
                }
                roots_cap *= SPILL_GROWTH;
                rcnt_cap *= SPILL_GROWTH;
                role_cap *= SPILL_GROWTH;
            }
        } else if rc == CK_ERR_OK {
            (
                stack_roots.as_slice(),
                stack_root_lens.as_slice(),
                stack_role_spans.as_slice(),
                stack_role_vers.as_slice(),
            )
        } else {
            return Err(TufError("invalid checkpoint: malformed JSON".into()));
        };

        let span_str = |s: u64, e: u64| -> Result<String, TufError> {
            std::str::from_utf8(&strings[s as usize..e as usize])
                .map(str::to_owned)
                .map_err(|err| TufError(format!("invalid checkpoint: {err}")))
        };

        let root_count = out[CK_OUT_ROOT_COUNT] as usize;
        let mut roots = Vec::with_capacity(root_count);
        let mut pos = 0usize;
        for &len in &root_lens[..root_count] {
            let n = len as usize;
            roots.push(roots_flat[pos..pos + n].to_vec());
            pos += n;
        }

        let role_count = out[CK_OUT_ROLE_COUNT] as usize;
        let mut role_versions = BTreeMap::new();
        for k in 0..role_count {
            let name = span_str(
                role_spans[k * CK_ROLE_SPAN_WORDS],
                role_spans[k * CK_ROLE_SPAN_WORDS + 1],
            )?;
            role_versions.insert(name, role_vers[k]);
        }

        Ok(Self {
            state: State {
                schema_version: out[CK_OUT_SCHEMA_VER] as u32,
                repository_id: span_str(out[CK_OUT_REPO_START], out[CK_OUT_REPO_END])?,
                bootstrap_sha256: span_str(out[CK_OUT_BOOT_START], out[CK_OUT_BOOT_END])?,
                roots,
                timestamp_version: out[CK_OUT_TS_VER],
                snapshot_version: out[CK_OUT_SNAP_VER],
                role_versions,
                verified_at: span_str(out[CK_OUT_VER_AT_START], out[CK_OUT_VER_AT_END])?,
            },
            checksum: span_str(out[CK_OUT_CSUM_START], out[CK_OUT_CSUM_END])?,
        })
    }
    pub fn to_json(&self) -> Result<Vec<u8>, TufError> {
        let CheckpointColumns {
            roots_flat,
            root_lens,
            role_names_flat,
            role_name_lens,
            role_versions,
        } = CheckpointColumns::from(&self.state);
        Ok(binding::tuf_encode_checkpoint_json(
            u64::from(self.state.schema_version),
            self.state.timestamp_version,
            self.state.snapshot_version,
            self.state.repository_id.as_bytes(),
            self.state.bootstrap_sha256.as_bytes(),
            self.state.verified_at.as_bytes(),
            self.checksum.as_bytes(),
            &roots_flat,
            &root_lens,
            &role_names_flat,
            &role_name_lens,
            &role_versions,
        ))
    }
    pub fn root_version(&self) -> Result<u64, TufError> {
        parse_root_version(
            self.state
                .roots
                .last()
                .ok_or_else(|| TufError("empty root chain".into()))?,
        )
    }
}

/// Bytes become available only after complete authenticated verification and expiry rechecks.
#[derive(Debug)]
pub struct VerifiedUpdate {
    pub bytes: Vec<u8>,
    pub target_name: String,
    pub length: u64,
    pub sha256: String,
    pub custom: BTreeMap<String, serde_json::Value>,
    pub metadata: MetadataVersions,
    pub checkpoint: Checkpoint,
    pub verified_at: String,
}

/// Complete-call progress, including authenticated metadata accepted before a later failure.
/// Persist `checkpoint` on both success and failure. Cancellation/process failure returns no progress.
#[derive(Debug)]
pub struct VerificationAttempt {
    pub checkpoint: Option<Checkpoint>,
    pub result: Result<VerifiedUpdate, TufError>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MetadataVersions {
    pub root: u64,
    pub timestamp: u64,
    pub snapshot: u64,
    pub roles: BTreeMap<String, u64>,
}

#[derive(Debug)]
pub struct TufError(String);
impl std::fmt::Display for TufError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for TufError {}
impl From<std::io::Error> for TufError {
    fn from(e: std::io::Error) -> Self {
        Self(e.to_string())
    }
}
fn fail<T>(s: impl Into<String>) -> Result<T, TufError> {
    Err(TufError(s.into()))
}
fn hash(bytes: &[u8]) -> String {
    String::from_utf8(binding::tuf_sha256_hex(bytes)).unwrap_or_default()
}
// Shared ABI packing for the checkpoint codec, checksum and durable progress.
struct CheckpointColumns {
    roots_flat: Vec<u8>,
    root_lens: Vec<u64>,
    role_names_flat: Vec<u8>,
    role_name_lens: Vec<u64>,
    role_versions: Vec<u64>,
}

impl From<&State> for CheckpointColumns {
    fn from(state: &State) -> Self {
        let mut roots_flat = Vec::new();
        let mut root_lens = Vec::with_capacity(state.roots.len());
        for root in &state.roots {
            roots_flat.extend_from_slice(root);
            root_lens.push(root.len() as u64);
        }
        let mut role_names_flat = Vec::new();
        let mut role_name_lens = Vec::with_capacity(state.role_versions.len());
        let mut role_versions = Vec::with_capacity(state.role_versions.len());
        for (name, &ver) in &state.role_versions {
            role_names_flat.extend_from_slice(name.as_bytes());
            role_name_lens.push(name.len() as u64);
            role_versions.push(ver);
        }
        Self {
            roots_flat,
            root_lens,
            role_names_flat,
            role_name_lens,
            role_versions,
        }
    }
}

fn state_checksum(state: &State) -> Result<String, TufError> {
    let CheckpointColumns {
        roots_flat,
        root_lens,
        role_names_flat,
        role_name_lens,
        role_versions,
    } = CheckpointColumns::from(state);
    let digest = binding::tuf_state_checksum(
        u64::from(state.schema_version),
        state.timestamp_version,
        state.snapshot_version,
        state.repository_id.as_bytes(),
        state.bootstrap_sha256.as_bytes(),
        state.verified_at.as_bytes(),
        &roots_flat,
        &root_lens,
        &role_names_flat,
        &role_name_lens,
        &role_versions,
    );
    String::from_utf8(digest).map_err(|e| TufError(e.to_string()))
}
fn parse_root(bytes: &[u8]) -> Result<Signed<Root>, TufError> {
    serde_json::from_slice(bytes).map_err(|e| TufError(format!("invalid root: {e}")))
}
fn bound_json_bytes(bytes: &[u8], limits: &Limits, invalid_prefix: &str) -> Result<(), TufError> {
    let max_nodes = (limits.files as u64).saturating_mul(limits.roles as u64);
    match binding::tuf_bound_json(
        bytes,
        limits.json_depth as u64,
        max_nodes,
        limits.files as u64,
    ) {
        BOUND_OK => Ok(()),
        BOUND_INVALID_JSON => fail(format!("{invalid_prefix}: malformed JSON")),
        BOUND_TRAVERSAL_LIMIT => fail("metadata JSON traversal exceeds limit"),
        BOUND_COLLECTION_LIMIT => fail("metadata collection exceeds limit"),
        _ => fail("unexpected JSON validator status"),
    }
}
fn bounded_root(bytes: &[u8], limits: &Limits) -> Result<Signed<Root>, TufError> {
    bound_json_bytes(bytes, limits, "invalid root JSON")?;
    // Parse original bytes so Tough's duplicate key checks are preserved.
    parse_root(bytes)
}
fn valid_name(name: &str) -> bool {
    binding::tuf_valid_name(name)
}
fn safe_component(part: &str) -> bool {
    binding::tuf_safe_component(part)
}

/// Verifies an Ed25519 TUF role quorum over canonicalized `signed` payload bytes
/// using `@vesper/loom-tuf` and `@vesper/crypto`.
pub fn verify_ed25519_quorum(
    payload: &[u8],
    role_keyids: &[u8],
    threshold: u64,
    pubkeys: &[u8],
    sigs: &[u8],
) -> Result<(), TufError> {
    match binding::tuf_verify_ed25519_quorum(payload, role_keyids, threshold, pubkeys, sigs) {
        QUORUM_OK => Ok(()),
        QUORUM_INVALID_THRESHOLD => fail("invalid role threshold"),
        QUORUM_BAD_INPUT => fail("malformed quorum input buffer"),
        _ => fail("role signature threshold not met"),
    }
}

/// A TUF key type together with its one signature scheme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleKeyKind {
    /// `ed25519`: a raw 32-byte public key.
    Ed25519,
    /// `ecdsa-sha2-nistp256`: an uncompressed SEC1 point, ASN.1 signatures.
    EcdsaP256,
    /// `rsassa-pss-sha256`: a DER `RSAPublicKey`, 2048 to 8192 bits.
    RsaPssSha256,
}

impl RoleKeyKind {
    fn code(self) -> u64 {
        match self {
            RoleKeyKind::Ed25519 => KEY_KIND_ED25519,
            RoleKeyKind::EcdsaP256 => KEY_KIND_ECDSA_P256,
            RoleKeyKind::RsaPssSha256 => KEY_KIND_RSA_PSS_SHA256,
        }
    }

    /// The kind a `@vesper/loom-tuf` key-kind code names, if any.
    fn from_code(code: u64) -> Option<Self> {
        match code {
            KEY_KIND_ED25519 => Some(RoleKeyKind::Ed25519),
            KEY_KIND_ECDSA_P256 => Some(RoleKeyKind::EcdsaP256),
            KEY_KIND_RSA_PSS_SHA256 => Some(RoleKeyKind::RsaPssSha256),
            _ => None,
        }
    }
}

/// A decoded verification key of a root or delegation.
#[derive(Clone, Copy, Debug)]
pub struct RoleKey<'a> {
    pub id: [u8; KEYID_LEN],
    pub kind: RoleKeyKind,
    pub public: &'a [u8],
}

/// One signature of a signed role.
#[derive(Clone, Copy, Debug)]
pub struct RoleSignature<'a> {
    pub keyid: [u8; KEYID_LEN],
    pub sig: &'a [u8],
}

/// Checks a role's signature threshold over the canonical `signed` bytes
/// with `@vesper/loom-tuf` (Ed25519, ECDSA P-256 and RSA-PSS keys). A
/// repeated signature keyid is an error; unauthorized or unknown keys and bad
/// signatures do not count.
pub fn verify_role_quorum(
    payload: &[u8],
    role_keyids: &[[u8; KEYID_LEN]],
    threshold: u64,
    keys: &[RoleKey<'_>],
    signatures: &[RoleSignature<'_>],
) -> Result<(), TufError> {
    let role_keyids = role_keyids.concat();
    let key_ids = keys.iter().flat_map(|k| k.id).collect::<Vec<u8>>();
    let key_kinds: Vec<u64> = keys.iter().map(|k| k.kind.code()).collect();
    let key_flat = keys
        .iter()
        .flat_map(|k| k.public.to_vec())
        .collect::<Vec<u8>>();
    let key_lens: Vec<u64> = keys.iter().map(|k| k.public.len() as u64).collect();
    let sig_ids = signatures.iter().flat_map(|s| s.keyid).collect::<Vec<u8>>();
    let sig_flat = signatures
        .iter()
        .flat_map(|s| s.sig.to_vec())
        .collect::<Vec<u8>>();
    let sig_lens: Vec<u64> = signatures.iter().map(|s| s.sig.len() as u64).collect();
    match binding::tuf_verify_role_quorum(
        payload,
        &role_keyids,
        threshold,
        &key_ids,
        &key_kinds,
        &key_flat,
        &key_lens,
        &sig_ids,
        &sig_flat,
        &sig_lens,
    ) {
        QUORUM_OK => Ok(()),
        QUORUM_INVALID_THRESHOLD => fail("invalid role threshold"),
        QUORUM_BAD_INPUT => fail("malformed quorum input buffer"),
        QUORUM_DUPLICATE_KEYID => fail("duplicate signature keyid"),
        _ => fail("role signature threshold not met"),
    }
}

/// Why [`canonical_json`] could not produce canonical bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanonicalJsonError {
    /// Not valid JSON (or nested deeper than serde_json's limit of 128).
    Invalid,
    /// A number is a float, which canonical JSON forbids.
    Float,
}

const CANON_OK: u64 = 0;
const CANON_INVALID: u64 = 1;
const CANON_FLOAT: u64 = 2;

/// The OLPC canonical JSON form of a JSON document (sorted keys, string runs
/// NFC-normalized, only the quote and backslash escaped, integers only), computed by
/// `@vesper/loom-tuf`; the bytes `tough` signs and checks.
pub fn canonical_json(document: &[u8]) -> Result<Vec<u8>, CanonicalJsonError> {
    let mut out = Vec::new();
    match binding::tuf_canonical_json(document, &mut out) {
        CANON_OK => Ok(out),
        CANON_FLOAT => Err(CanonicalJsonError::Float),
        CANON_INVALID => Err(CanonicalJsonError::Invalid),
        _ => Err(CanonicalJsonError::Invalid),
    }
}

/// `expires` as `tough` serializes it when it re-serializes a role to check
/// its signatures: the fewest of 0, 3, 6 or 9 fractional digits that keep the
/// value, always `Z`.
fn expires_text(ts: jiff::Timestamp) -> String {
    let precision =
        binding::tuf_expires_precision(u64::from(ts.subsec_nanosecond().unsigned_abs())) as usize;
    format!("{ts:.precision$}")
}

/// The canonical-JSON text of the `expires` field with `value`.
#[cfg(test)]
fn expires_field(value: &str) -> String {
    format!("\"expires\":\"{value}\"")
}

/// The signed payload with `expires` in the form `tough` signs. The field is
/// found by its canonical text (`"expires":"..."`, first occurrence); a form
/// that already matches is left alone, so any other occurrence only makes a
/// signature fail to verify, never verify.
fn normalize_expires(payload: Vec<u8>, raw: &str, ts: jiff::Timestamp) -> Vec<u8> {
    let normalized = expires_text(ts);
    let mut out = Vec::new();
    if binding::tuf_normalize_expires(&payload, raw.as_bytes(), normalized.as_bytes(), &mut out) {
        out
    } else {
        payload
    }
}

/// A decoded `keys` entry of root or delegation metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedKey {
    /// The key id: SHA-256 of the key's canonical JSON.
    pub id: [u8; KEYID_LEN],
    pub kind: RoleKeyKind,
    /// Raw Ed25519 key, uncompressed P-256 point or DER `RSAPublicKey`.
    pub public: Vec<u8>,
}

const KEY_DECODE_INVALID: u64 = 0;

/// Decodes one key object (`keytype`, `scheme`, `keyval.public`) with
/// `@vesper/loom-tuf`: its typed public key and key id, as `tough` reads a
/// `Key` and computes `Key::key_id`. `None` when `tough` would refuse the
/// key or could not compute its id.
pub fn decode_key(key_json: &[u8]) -> Option<DecodedKey> {
    let mut public = Vec::new();
    let mut id = Vec::new();
    let code = binding::tuf_decode_key(key_json, &mut public, &mut id);
    if code == KEY_DECODE_INVALID {
        return None;
    }
    let kind = RoleKeyKind::from_code(code)?;
    Some(DecodedKey {
        id: id.try_into().ok()?,
        kind,
        public,
    })
}

/// The role types of a root's `roles` map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RootRole {
    Root,
    Snapshot,
    Targets,
    Timestamp,
    DelegatedTargets,
}

/// One role of a root: its threshold and the 32-byte key ids it names (ids
/// of other lengths name no key and are dropped).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootRoleKeys {
    pub role: RootRole,
    pub threshold: u64,
    pub keyids: Vec<[u8; KEYID_LEN]>,
}

/// The `signed` part of a parsed `root.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedRoot {
    pub version: u64,
    pub consistent_snapshot: bool,
    pub expires: jiff::Timestamp,
    /// The canonical bytes of `signed`, which the signatures cover.
    pub payload: Vec<u8>,
    pub keys: Vec<DecodedKey>,
    pub roles: Vec<RootRoleKeys>,
}

const ROOT_OK: u64 = 0;
// Head words of `tuf_parse_root`.
const ROOT_NUM_VERSION: usize = 0;
const ROOT_NUM_CONSISTENT: usize = 1;
const ROOT_NUM_KEY_COUNT: usize = 2;
const ROOT_NUM_ROLE_COUNT: usize = 3;
const ROOT_NUM_PAYLOAD_LEN: usize = 4;
const ROOT_NUM_EXPIRES_LEN: usize = 5;
const ROOT_HEAD_WORDS: usize = 6;
/// Words per key after the head: its kind (in a run of kinds) and its length (in a run of lengths).
const ROOT_KEY_WORDS: usize = 2;
// Fields of one role entry.
const ROOT_ROLE_FIELD_ROLE: usize = 0;
const ROOT_ROLE_FIELD_THRESHOLD: usize = 1;
const ROOT_ROLE_FIELD_KEYID_COUNT: usize = 2;
const ROOT_ROLE_FIELDS: usize = 3;

// Role codes of `tuf_parse_root`.
const ROLE_ROOT: u64 = 1;
const ROLE_SNAPSHOT: u64 = 2;
const ROLE_TARGETS: u64 = 3;
const ROLE_TIMESTAMP: u64 = 4;
const ROLE_DELEGATED_TARGETS: u64 = 5;

#[cfg(any(test, feature = "vesper-root-time"))]
fn vesper_root_time(text: &str) -> Option<jiff::Timestamp> {
    let mut instant = [0; 2];
    if !binding::tuf_root_time(text.as_bytes(), &mut instant) {
        return None;
    }
    let [seconds, nanos] = instant;
    jiff::Timestamp::new(seconds as i64, i32::try_from(nanos).ok()?).ok()
}

fn parse_public_expiry(text: &str) -> Result<jiff::Timestamp, jiff::Error> {
    #[cfg(feature = "vesper-root-time")]
    if let Some(instant) = vesper_root_time(text) {
        return Ok(instant);
    }
    // Fall back to Jiff for timestamp forms the Vesper reader does not recognize.
    text.parse()
}

fn parse_role_expiry(text: &str) -> Result<jiff::Timestamp, TufError> {
    parse_public_expiry(text).map_err(|e| TufError(format!("invalid expiry: {e}")))
}

fn parse_root_expiry(text: &str) -> Result<jiff::Timestamp, TufError> {
    parse_public_expiry(text).map_err(|e| TufError(format!("invalid root expiry: {e}")))
}

fn parse_root_version(doc: &[u8]) -> Result<u64, TufError> {
    let header = binding::tuf_root_header(doc);
    let view = header.as_ref();
    if view.version() == 0 {
        return fail("invalid root");
    }
    // Use the same timestamp contract and errors as the full root reader.
    parse_root_expiry(
        std::str::from_utf8(view.expires().as_slice())
            .map_err(|_| TufError("invalid root".into()))?,
    )?;
    Ok(view.version())
}

/// Parses a `root.json` (the `signed` root, `signatures` as an array) with
/// `@vesper/loom-tuf`, as `tough` reads `Signed<Root>`: every key must be a
/// key `tough` reads whose id is the one it is listed under, ids are
/// unique, and role names, thresholds, version and the `_type` tag are
/// checked. `expires` is parsed here with `jiff`. Each signature is the
/// caller's to read.
pub fn parse_root_document(doc: &[u8]) -> Result<ParsedRoot, TufError> {
    let bad = || TufError("invalid root".into());
    let mut nums = Vec::new();
    let mut blob = Vec::new();
    if binding::tuf_parse_root(doc, &mut nums, &mut blob) != ROOT_OK || nums.len() < ROOT_HEAD_WORDS
    {
        return Err(bad());
    }
    let take = |blob: &mut &[u8], n: usize| -> Result<Vec<u8>, TufError> {
        if blob.len() < n {
            return Err(bad());
        }
        let (head, rest) = blob.split_at(n);
        *blob = rest;
        Ok(head.to_vec())
    };
    let (version, consistent, key_count, role_count, payload_len, expires_len) = (
        nums[ROOT_NUM_VERSION],
        nums[ROOT_NUM_CONSISTENT],
        nums[ROOT_NUM_KEY_COUNT] as usize,
        nums[ROOT_NUM_ROLE_COUNT] as usize,
        nums[ROOT_NUM_PAYLOAD_LEN] as usize,
        nums[ROOT_NUM_EXPIRES_LEN] as usize,
    );
    if nums.len() != ROOT_HEAD_WORDS + ROOT_KEY_WORDS * key_count + ROOT_ROLE_FIELDS * role_count {
        return Err(bad());
    }
    let mut rest = blob.as_slice();
    let payload = take(&mut rest, payload_len)?;
    let expires = String::from_utf8(take(&mut rest, expires_len)?).map_err(|_| bad())?;
    let parsed_expires = parse_root_expiry(&expires)?;
    let payload = normalize_expires(payload, &expires, parsed_expires);
    let expires = parsed_expires;
    let kinds = &nums[ROOT_HEAD_WORDS..ROOT_HEAD_WORDS + key_count];
    let lens = &nums[ROOT_HEAD_WORDS + key_count..ROOT_HEAD_WORDS + ROOT_KEY_WORDS * key_count];
    let mut ids = Vec::with_capacity(key_count);
    for _ in 0..key_count {
        let id: [u8; KEYID_LEN] = take(&mut rest, KEYID_LEN)?.try_into().map_err(|_| bad())?;
        ids.push(id);
    }
    let mut keys = Vec::with_capacity(key_count);
    for ((id, kind), len) in ids.into_iter().zip(kinds).zip(lens) {
        let kind = RoleKeyKind::from_code(*kind).ok_or_else(bad)?;
        keys.push(DecodedKey {
            id,
            kind,
            public: take(&mut rest, *len as usize)?,
        });
    }
    let mut roles = Vec::with_capacity(role_count);
    for fields in nums[ROOT_HEAD_WORDS + ROOT_KEY_WORDS * key_count..].chunks(ROOT_ROLE_FIELDS) {
        let role = match fields[ROOT_ROLE_FIELD_ROLE] {
            ROLE_ROOT => RootRole::Root,
            ROLE_SNAPSHOT => RootRole::Snapshot,
            ROLE_TARGETS => RootRole::Targets,
            ROLE_TIMESTAMP => RootRole::Timestamp,
            ROLE_DELEGATED_TARGETS => RootRole::DelegatedTargets,
            _ => return Err(bad()),
        };
        let keyid_count = fields[ROOT_ROLE_FIELD_KEYID_COUNT];
        let mut keyids = Vec::with_capacity(keyid_count as usize);
        for _ in 0..keyid_count {
            keyids.push(take(&mut rest, KEYID_LEN)?.try_into().map_err(|_| bad())?);
        }
        roles.push(RootRoleKeys {
            role,
            threshold: fields[ROOT_ROLE_FIELD_THRESHOLD],
            keyids,
        });
    }
    if !rest.is_empty() {
        return Err(bad());
    }
    Ok(ParsedRoot {
        version,
        consistent_snapshot: consistent != 0,
        expires,
        payload,
        keys,
        roles,
    })
}

/// One entry of a document's `signatures` array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedSignature {
    /// Hex-decoded `keyid`, of any length.
    pub keyid: Vec<u8>,
    pub sig: Vec<u8>,
}

const SIGS_OK: u64 = 0;
// Words of `tuf_parse_signatures`: the count, then a keyid length and a sig length per entry.
const SIGS_NUM_COUNT: usize = 0;
const SIGS_HEAD_WORDS: usize = 1;
const SIGS_ENTRY_KEYID_LEN: usize = 0;
const SIGS_ENTRY_SIG_LEN: usize = 1;
const SIGS_ENTRY_WORDS: usize = 2;

/// Reads the `signatures` array of a signed metadata document with
/// `@vesper/loom-tuf`, as `tough` reads `Vec<Signature>`.
pub fn parse_signatures(doc: &[u8]) -> Result<Vec<ParsedSignature>, TufError> {
    let bad = || TufError("invalid signatures".into());
    let mut nums = Vec::new();
    let mut blob = Vec::new();
    if binding::tuf_parse_signatures(doc, &mut nums, &mut blob) != SIGS_OK || nums.is_empty() {
        return Err(bad());
    }
    let count = nums[SIGS_NUM_COUNT] as usize;
    if nums.len() != SIGS_HEAD_WORDS + SIGS_ENTRY_WORDS * count {
        return Err(bad());
    }
    let mut rest = blob.as_slice();
    let mut sigs = Vec::with_capacity(count);
    for lens in nums[SIGS_HEAD_WORDS..].chunks(SIGS_ENTRY_WORDS) {
        let (id_len, sig_len) = (
            lens[SIGS_ENTRY_KEYID_LEN] as usize,
            lens[SIGS_ENTRY_SIG_LEN] as usize,
        );
        if rest.len() < id_len + sig_len {
            return Err(bad());
        }
        let (id, tail) = rest.split_at(id_len);
        let (sig, tail) = tail.split_at(sig_len);
        sigs.push(ParsedSignature {
            keyid: id.to_vec(),
            sig: sig.to_vec(),
        });
        rest = tail;
    }
    if rest.is_empty() {
        Ok(sigs)
    } else {
        Err(bad())
    }
}

/// Checks `signatures` over `payload` against a root's keys and the entry
/// for `role`, as `Root::verify_role`: the role must exist, a repeated
/// signature key id of any length is an error, and enough signatures must
/// verify.
pub fn verify_role_signatures(
    payload: &[u8],
    role: Option<&RootRoleKeys>,
    keys: &[DecodedKey],
    signatures: &[ParsedSignature],
) -> Result<(), TufError> {
    let role = role.ok_or_else(|| TufError("missing role".into()))?;
    for (i, sig) in signatures.iter().enumerate() {
        if signatures[..i].iter().any(|prev| prev.keyid == sig.keyid) {
            return fail("duplicate signature keyid");
        }
    }
    let role_keys: Vec<RoleKey<'_>> = keys
        .iter()
        .map(|k| RoleKey {
            id: k.id,
            kind: k.kind,
            public: &k.public,
        })
        .collect();
    // A key id of another length names no key, so its signature cannot count.
    let sigs: Vec<RoleSignature<'_>> = signatures
        .iter()
        .filter_map(|s| {
            Some(RoleSignature {
                keyid: s.keyid.as_slice().try_into().ok()?,
                sig: &s.sig,
            })
        })
        .collect();
    verify_role_quorum(payload, &role.keyids, role.threshold, &role_keys, &sigs)
}

impl ParsedRoot {
    /// The entry of the `roles` map for `role`.
    pub fn role(&self, role: RootRole) -> Option<&RootRoleKeys> {
        self.roles.iter().find(|r| r.role == role)
    }
}

/// Checks a trusted root's own signatures, as `tough` does for the root it
/// starts from.
pub fn verify_trusted_root(doc: &[u8]) -> Result<ParsedRoot, TufError> {
    let root = parse_root_document(doc)?;
    let sigs = parse_signatures(doc)?;
    verify_role_signatures(&root.payload, root.role(RootRole::Root), &root.keys, &sigs)?;
    Ok(root)
}

/// One step of the root chain: `new_doc` must be signed by the current
/// root's root keys and by its own, and its version must be the current
/// version plus one, as `tough`'s `load_root`.
pub fn verify_root_update(current: &ParsedRoot, new_doc: &[u8]) -> Result<ParsedRoot, TufError> {
    let new = parse_root_document(new_doc)?;
    let sigs = parse_signatures(new_doc)?;
    verify_role_signatures(
        &new.payload,
        current.role(RootRole::Root),
        &current.keys,
        &sigs,
    )?;
    verify_role_signatures(&new.payload, new.role(RootRole::Root), &new.keys, &sigs)?;
    if current.version.checked_add(1) != Some(new.version) {
        return fail("root version is not the next version");
    }
    Ok(new)
}

/// One `meta` entry of a timestamp or snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetaFile {
    pub name: String,
    pub version: u64,
    pub length: Option<u64>,
    /// Hex-decoded `hashes.sha256`, of any length.
    pub sha256: Option<Vec<u8>>,
}

/// The `signed` part of a timestamp or snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedMetaRole {
    pub version: u64,
    pub expires: jiff::Timestamp,
    /// The canonical bytes of `signed`, which the signatures cover.
    pub payload: Vec<u8>,
    pub files: Vec<MetaFile>,
}

const META_OK: u64 = 0;
// Head words of `tuf_parse_meta_role`.
const META_NUM_VERSION: usize = 0;
const META_NUM_EXPIRES_LEN: usize = 1;
const META_NUM_PAYLOAD_LEN: usize = 2;
const META_NUM_COUNT: usize = 3;
const META_HEAD_WORDS: usize = 4;
// Words of one `meta` entry.
const META_ENTRY_NAME_LEN: usize = 0;
const META_ENTRY_VERSION: usize = 1;
const META_ENTRY_FLAGS: usize = 2;
const META_ENTRY_LENGTH: usize = 3;
const META_ENTRY_SHA_LEN: usize = 4;
const META_ENTRY_WORDS: usize = 5;
const META_HAS_LENGTH: u64 = 1;
const META_HAS_HASHES: u64 = 2;

/// Parses a timestamp or snapshot document with `@vesper/loom-tuf`, as
/// `tough` reads `Signed<Timestamp>` and `Signed<Snapshot>`. A `meta` name
/// given twice is refused (`tough` keeps the last entry), and so is an
/// explicit `null` `length` or `hashes`.
pub fn parse_meta_role(doc: &[u8]) -> Result<ParsedMetaRole, TufError> {
    let bad = || TufError("invalid metadata".into());
    let mut nums = Vec::new();
    let mut blob = Vec::new();
    if binding::tuf_parse_meta_role(doc, &mut nums, &mut blob) != META_OK
        || nums.len() < META_HEAD_WORDS
    {
        return Err(bad());
    }
    let (version, expires_len, payload_len, count) = (
        nums[META_NUM_VERSION],
        nums[META_NUM_EXPIRES_LEN] as usize,
        nums[META_NUM_PAYLOAD_LEN] as usize,
        nums[META_NUM_COUNT] as usize,
    );
    if nums.len() != META_HEAD_WORDS + META_ENTRY_WORDS * count
        || blob.len() < payload_len + expires_len
    {
        return Err(bad());
    }
    let (payload, rest) = blob.split_at(payload_len);
    let (expires, mut rest) = rest.split_at(expires_len);
    let raw_expires = std::str::from_utf8(expires).map_err(|_| bad())?;
    let expires = parse_role_expiry(raw_expires)?;
    let payload = normalize_expires(payload.to_vec(), raw_expires, expires);
    let mut files = Vec::with_capacity(count);
    for entry in nums[META_HEAD_WORDS..].chunks(META_ENTRY_WORDS) {
        let (name_len, file_version, flags, length, sha_len) = (
            entry[META_ENTRY_NAME_LEN] as usize,
            entry[META_ENTRY_VERSION],
            entry[META_ENTRY_FLAGS],
            entry[META_ENTRY_LENGTH],
            entry[META_ENTRY_SHA_LEN] as usize,
        );
        if rest.len() < name_len + sha_len {
            return Err(bad());
        }
        let (name, tail) = rest.split_at(name_len);
        let (sha, tail) = tail.split_at(sha_len);
        rest = tail;
        files.push(MetaFile {
            name: String::from_utf8(name.to_vec()).map_err(|_| bad())?,
            version: file_version,
            length: (flags & META_HAS_LENGTH != 0).then_some(length),
            sha256: (flags & META_HAS_HASHES != 0).then(|| sha.to_vec()),
        });
    }
    if !rest.is_empty() {
        return Err(bad());
    }
    Ok(ParsedMetaRole {
        version,
        expires,
        payload,
        files,
    })
}

fn verify_meta_role(
    root: &ParsedRoot,
    role: RootRole,
    doc: &[u8],
) -> Result<ParsedMetaRole, TufError> {
    let parsed = parse_meta_role(doc)?;
    let sigs = parse_signatures(doc)?;
    verify_role_signatures(&parsed.payload, root.role(role), &root.keys, &sigs)?;
    Ok(parsed)
}

/// Checks a timestamp against the root, as `tough`'s `load_timestamp`
/// does before any version or expiry check: signed by the timestamp role,
/// and `meta` holds exactly one entry, `snapshot.json`.
pub fn verify_timestamp(root: &ParsedRoot, doc: &[u8]) -> Result<ParsedMetaRole, TufError> {
    let parsed = verify_meta_role(root, RootRole::Timestamp, doc)?;
    if parsed.files.len() != 1 || parsed.files[0].name != SNAPSHOT_METADATA {
        return fail("timestamp meta must hold exactly snapshot.json");
    }
    Ok(parsed)
}

/// Checks a snapshot's signatures against the root's snapshot role.
pub fn verify_snapshot(root: &ParsedRoot, doc: &[u8]) -> Result<ParsedMetaRole, TufError> {
    verify_meta_role(root, RootRole::Snapshot, doc)
}

/// One target entry of a `targets` or delegated role document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetEntry {
    pub name: String,
    pub length: u64,
    /// Hex-decoded `hashes.sha256`, of any length.
    pub sha256: Vec<u8>,
}

/// Path scope of a delegated role (`paths` vs `path_hash_prefixes`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DelegatedPathSet {
    None,
    Paths(Vec<String>),
    PathHashPrefixes(Vec<String>),
}

/// One delegated role entry under `targets.delegations.roles`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedDelegatedRole {
    pub name: String,
    pub threshold: u64,
    pub terminating: bool,
    pub keyids: Vec<[u8; KEYID_LEN]>,
    pub paths: DelegatedPathSet,
}

/// `delegations` of a parsed `targets` document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedDelegations {
    pub keys: Vec<DecodedKey>,
    pub roles: Vec<ParsedDelegatedRole>,
}

/// The `signed` part of a `targets` or delegated targets document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedTargets {
    pub version: u64,
    pub expires: jiff::Timestamp,
    /// The canonical bytes of `signed`, which the signatures cover.
    pub payload: Vec<u8>,
    pub targets: Vec<TargetEntry>,
    pub delegations: Option<ParsedDelegations>,
}

const TGT_OK: u64 = 0;
// Head words of `tuf_parse_targets`.
const TGT_NUM_VERSION: usize = 0;
const TGT_NUM_EXPIRES_LEN: usize = 1;
const TGT_NUM_PAYLOAD_LEN: usize = 2;
const TGT_NUM_TARGET_COUNT: usize = 3;
const TGT_NUM_HAS_DELEGATIONS: usize = 4;
const TGT_NUM_KEY_COUNT: usize = 5;
const TGT_NUM_ROLE_COUNT: usize = 6;
const TGT_HEAD_WORDS: usize = 7;
// Words of one target entry.
const TGT_ENTRY_NAME_LEN: usize = 0;
const TGT_ENTRY_LENGTH: usize = 1;
const TGT_ENTRY_SHA_LEN: usize = 2;
const TGT_ENTRY_WORDS: usize = 3;
// Words of one delegation key.
const TGT_KEY_KIND: usize = 0;
const TGT_KEY_PUBLIC_LEN: usize = 1;
const TGT_KEY_WORDS: usize = 2;
// Words of one delegated role.
const TGT_ROLE_NAME_LEN: usize = 0;
const TGT_ROLE_THRESHOLD: usize = 1;
const TGT_ROLE_TERMINATING: usize = 2;
const TGT_ROLE_KEYID_COUNT: usize = 3;
const TGT_ROLE_PATH_KIND: usize = 4;
const TGT_ROLE_PATH_COUNT: usize = 5;
const TGT_ROLE_WORDS: usize = 6;

const TGT_PATH_NONE: u64 = 0;
const TGT_PATH_PATHS: u64 = 1;
const TGT_PATH_PREFIXES: u64 = 2;

/// Parses a `targets` (or delegated role) document with `@vesper/loom-tuf`,
/// as `tough` reads `Signed<Targets>`. Duplicate target names and explicit
/// `null` delegations/paths are refused so canonical bytes match `tough`.
pub fn parse_targets_document(doc: &[u8]) -> Result<ParsedTargets, TufError> {
    let bad = || TufError("invalid targets metadata".into());
    let mut nums = Vec::new();
    let mut blob = Vec::new();
    if binding::tuf_parse_targets(doc, &mut nums, &mut blob) != TGT_OK
        || nums.len() < TGT_HEAD_WORDS
    {
        return Err(bad());
    }
    let version = nums[TGT_NUM_VERSION];
    let expires_len = nums[TGT_NUM_EXPIRES_LEN] as usize;
    let payload_len = nums[TGT_NUM_PAYLOAD_LEN] as usize;
    let target_count = nums[TGT_NUM_TARGET_COUNT] as usize;
    let has_delegations = nums[TGT_NUM_HAS_DELEGATIONS] != 0;
    let key_count = nums[TGT_NUM_KEY_COUNT] as usize;
    let role_count = nums[TGT_NUM_ROLE_COUNT] as usize;

    let entry_start = TGT_HEAD_WORDS;
    let key_start = entry_start + TGT_ENTRY_WORDS * target_count;
    let role_start = key_start + TGT_KEY_WORDS * key_count;
    let path_lens_start = role_start + TGT_ROLE_WORDS * role_count;
    if nums.len() < path_lens_start {
        return Err(bad());
    }
    let total_paths: usize = nums[role_start..path_lens_start]
        .chunks(TGT_ROLE_WORDS)
        .map(|r| r[TGT_ROLE_PATH_COUNT] as usize)
        .sum();
    if nums.len() != path_lens_start + total_paths {
        return Err(bad());
    }

    let take = |rest: &mut &[u8], n: usize| -> Result<Vec<u8>, TufError> {
        if rest.len() < n {
            return Err(bad());
        }
        let (head, tail) = rest.split_at(n);
        *rest = tail;
        Ok(head.to_vec())
    };

    let mut rest = blob.as_slice();
    let payload = take(&mut rest, payload_len)?;
    let raw_expires_bytes = take(&mut rest, expires_len)?;
    let raw_expires = std::str::from_utf8(&raw_expires_bytes).map_err(|_| bad())?;
    let expires = parse_role_expiry(raw_expires)?;
    let payload = normalize_expires(payload, raw_expires, expires);

    let mut targets = Vec::with_capacity(target_count);
    for entry in nums[entry_start..key_start].chunks(TGT_ENTRY_WORDS) {
        let name_len = entry[TGT_ENTRY_NAME_LEN] as usize;
        let length = entry[TGT_ENTRY_LENGTH];
        let sha_len = entry[TGT_ENTRY_SHA_LEN] as usize;
        let name = String::from_utf8(take(&mut rest, name_len)?).map_err(|_| bad())?;
        let sha256 = take(&mut rest, sha_len)?;
        targets.push(TargetEntry {
            name,
            length,
            sha256,
        });
    }

    let delegations = if has_delegations {
        let mut keyids = Vec::with_capacity(key_count);
        for _ in 0..key_count {
            let id: [u8; KEYID_LEN] = take(&mut rest, KEYID_LEN)?.try_into().map_err(|_| bad())?;
            keyids.push(id);
        }
        let mut keys = Vec::with_capacity(key_count);
        for (id, kfields) in keyids
            .into_iter()
            .zip(nums[key_start..role_start].chunks(TGT_KEY_WORDS))
        {
            let kind = RoleKeyKind::from_code(kfields[TGT_KEY_KIND]).ok_or_else(bad)?;
            keys.push(DecodedKey {
                id,
                kind,
                public: take(&mut rest, kfields[TGT_KEY_PUBLIC_LEN] as usize)?,
            });
        }
        let path_lens = &nums[path_lens_start..];
        let mut path_idx = 0usize;
        let mut roles = Vec::with_capacity(role_count);
        for rfields in nums[role_start..path_lens_start].chunks(TGT_ROLE_WORDS) {
            let name_len = rfields[TGT_ROLE_NAME_LEN] as usize;
            let threshold = rfields[TGT_ROLE_THRESHOLD];
            let terminating = rfields[TGT_ROLE_TERMINATING] != 0;
            let rkid_count = rfields[TGT_ROLE_KEYID_COUNT] as usize;
            let path_kind = rfields[TGT_ROLE_PATH_KIND];
            let path_count = rfields[TGT_ROLE_PATH_COUNT] as usize;
            let name = String::from_utf8(take(&mut rest, name_len)?).map_err(|_| bad())?;
            let mut rkeyids = Vec::with_capacity(rkid_count);
            for _ in 0..rkid_count {
                rkeyids.push(take(&mut rest, KEYID_LEN)?.try_into().map_err(|_| bad())?);
            }
            let mut pstrs = Vec::with_capacity(path_count);
            for _ in 0..path_count {
                let plen = path_lens[path_idx] as usize;
                path_idx += 1;
                pstrs.push(String::from_utf8(take(&mut rest, plen)?).map_err(|_| bad())?);
            }
            let paths = match path_kind {
                TGT_PATH_NONE => DelegatedPathSet::None,
                TGT_PATH_PATHS => DelegatedPathSet::Paths(pstrs),
                TGT_PATH_PREFIXES => DelegatedPathSet::PathHashPrefixes(pstrs),
                _ => return Err(bad()),
            };
            roles.push(ParsedDelegatedRole {
                name,
                threshold,
                terminating,
                keyids: rkeyids,
                paths,
            });
        }
        Some(ParsedDelegations { keys, roles })
    } else {
        None
    };

    if !rest.is_empty() {
        return Err(bad());
    }
    Ok(ParsedTargets {
        version,
        expires,
        payload,
        targets,
        delegations,
    })
}

/// Checks top-level `targets.json` signatures against the root's `targets` role.
pub fn verify_targets(root: &ParsedRoot, doc: &[u8]) -> Result<ParsedTargets, TufError> {
    let parsed = parse_targets_document(doc)?;
    let sigs = parse_signatures(doc)?;
    verify_role_signatures(
        &parsed.payload,
        root.role(RootRole::Targets),
        &root.keys,
        &sigs,
    )?;
    Ok(parsed)
}

/// Checks a delegated targets document's signatures against the parent
/// delegation's role definition and key pool.
pub fn verify_delegated_targets(
    role: &ParsedDelegatedRole,
    keys: &[DecodedKey],
    doc: &[u8],
) -> Result<ParsedTargets, TufError> {
    let parsed = parse_targets_document(doc)?;
    let sigs = parse_signatures(doc)?;
    let rk = RootRoleKeys {
        role: RootRole::DelegatedTargets,
        threshold: role.threshold,
        keyids: role.keyids.clone(),
    };
    verify_role_signatures(&parsed.payload, Some(&rk), keys, &sigs)?;
    Ok(parsed)
}

/// Validates JSON depth, node count, and collection bounds without building a DOM.
pub fn validate_json_bounds(bytes: &[u8], limits: &Limits) -> Result<(), TufError> {
    bound_json_bytes(bytes, limits, "invalid metadata JSON")
}

/// Validates a target name against the canonical ASCII path policy.
pub fn is_valid_target_name(name: &str) -> bool {
    valid_name(name)
}

/// Validates a delegation graph's depth and acyclicity under `limits`.
pub fn validate_delegation_graph(
    graph: &BTreeMap<String, Vec<String>>,
    limits: &Limits,
) -> Result<(), TufError> {
    check_graph_depth_port(graph, limits)
}

/// Computes the lowercase hex SHA-256 digest of `bytes` via `@vesper/loom-tuf`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hash(bytes)
}

/// Percent-encodes a TUF delegated role name via `@vesper/loom-tuf`.
pub fn percent_encode_role(role_name: &str) -> String {
    String::from_utf8(binding::tuf_percent_encode_role(role_name.as_bytes())).unwrap_or_default()
}

/// Percent-decodes a TUF metadata filename stem via `@vesper/loom-tuf`.
pub fn percent_decode_role(encoded: &str) -> Result<String, TufError> {
    String::from_utf8(binding::tuf_percent_decode_role(encoded.as_bytes()))
        .map_err(|_| TufError("invalid encoded metadata filename".into()))
}

/// Verify using real host time, safe expiry enforcement, and no network transport.
/// Failed calls return no target bytes and no checkpoint advancement; persist successful checkpoints
/// before using their bytes. Authenticated metadata preceding a later failure is NOT retained.
/// This permits rollback to the previous successful checkpoint on retry, a security limitation
/// beyond crash durability. This API does not implement the complete per-step TUF update protocol.
pub async fn verify_target(request: LocalRequest) -> Result<VerifiedUpdate, TufError> {
    verify_target_attempt(request).await.result
}

/// Preserve authenticated metadata advancement even when later metadata/target verification fails.
/// This returns progress only when the call completes; it is not durable per-step state or a
/// cancellation/crash-safe complete TUF updater. No failed result contains target bytes.
pub async fn verify_target_attempt(request: LocalRequest) -> VerificationAttempt {
    verify_target_attempt_with_sink(request, None).await
}

pub(crate) trait ProgressSink: Send + Sync {
    fn commit(&self, checkpoint: &Checkpoint) -> Result<(), TufError>;
    fn latch(&self, message: String);
    fn failure(&self) -> Option<String>;
    #[cfg(test)]
    fn observe_fetch(&self, _url: &Url) {}
}

pub(crate) async fn verify_target_attempt_with_sink(
    request: LocalRequest,
    sink: Option<Arc<dyn ProgressSink>>,
) -> VerificationAttempt {
    verify_staged_target(request, sink, None).await
}

async fn verify_staged_target(
    request: LocalRequest,
    sink: Option<Arc<dyn ProgressSink>>,
    deferred: Option<network::vesper::ConsistentTarget>,
) -> VerificationAttempt {
    let mut checkpoint = None;
    let mut result = verify_target_inner(request, &mut checkpoint, sink.clone(), deferred).await;
    if let Some(message) = sink.as_ref().and_then(|sink| sink.failure()) {
        result = Err(TufError(format!("durable fetch gate: {message}")));
    }
    if let Ok(update) = &result {
        checkpoint = Some(update.checkpoint.clone());
    }
    VerificationAttempt { checkpoint, result }
}

async fn verify_target_inner(
    request: LocalRequest,
    progress: &mut Option<Checkpoint>,
    sink: Option<Arc<dyn ProgressSink>>,
    deferred: Option<network::vesper::ConsistentTarget>,
) -> Result<VerifiedUpdate, TufError> {
    let LocalRequest {
        repository_id,
        bootstrap_root,
        metadata_dir,
        targets_dir,
        target_name,
        previous,
        limits,
    } = request;
    if repository_id.is_empty()
        || repository_id.len() > MAX_REPOSITORY_ID_BYTES
        || repository_id.chars().any(char::is_control)
    {
        return fail("invalid repository identity");
    }
    if !valid_name(&target_name) {
        return fail(
            "target name must be a supported ASCII relative path (letters, digits, /._~+@-)",
        );
    }
    validate_limits(&limits)?;
    if bootstrap_root.len() as u64 > limits.metadata_file_bytes {
        return fail("bootstrap root exceeds limit");
    }
    let bootstrap = bounded_root(&bootstrap_root, &limits)?;
    bootstrap
        .signed
        .verify_role(&bootstrap)
        .map_err(|e| TufError(format!("bootstrap root verification: {e}")))?;
    let bootstrap_sha256 = hash(&bootstrap_root);
    let mut roots = vec![bootstrap_root.clone()];
    let started = jiff::Timestamp::now();
    if let Some(old) = &previous {
        validate_checkpoint(
            old,
            &repository_id,
            &bootstrap_sha256,
            &bootstrap_root,
            &limits,
        )?;
        let old_time: jiff::Timestamp = old
            .state
            .verified_at
            .parse()
            .map_err(|_| TufError("invalid checkpoint time".into()))?;
        if started < old_time {
            return fail("system time precedes checkpoint");
        }
        roots = old.state.roots.clone();
    }
    let initial = previous
        .as_ref()
        .map(|checkpoint| checkpoint.state.clone())
        .unwrap_or_else(|| State {
            schema_version: CHECKPOINT_SCHEMA_VERSION,
            repository_id: repository_id.clone(),
            bootstrap_sha256: bootstrap_sha256.clone(),
            roots: roots.clone(),
            timestamp_version: 0,
            snapshot_version: 0,
            role_versions: BTreeMap::new(),
            verified_at: started.to_string(),
        });
    *progress = Some(make_checkpoint(initial, &limits)?);

    let staging = tempfile::tempdir()?;
    let metadata = staging.path().join(STAGING_METADATA_DIR);
    let targets = staging.path().join(STAGING_TARGETS_DIR);
    let mut files = 0;
    snapshot_tree(&metadata_dir, &metadata, &limits, true, &mut files)?;
    if deferred.is_none() {
        snapshot_tree(&targets_dir, &targets, &limits, false, &mut files)?;
    }
    preflight_metadata(&metadata, &limits)?;
    reserve_checkpoint_budget(
        &metadata,
        &progress.as_ref().expect("initialized progress").state,
        &limits,
    )?;
    let current = roots.last().expect("root chain is nonempty");
    if parse_root_version(current)?
        .checked_add(limits.root_updates as u64)
        .is_none()
    {
        return fail("root update version overflow");
    }
    let datastore = staging.path().join(STAGING_DATASTORE_DIR);
    fs::create_dir(&datastore)?;
    let loader =
        RepositoryLoader::new(current, directory_url(&metadata)?, directory_url(&targets)?);
    let shared_progress = Arc::new(Mutex::new(progress.clone()));
    let loader = if let Some(sink) = &sink {
        loader.transport(GatedFilesystem {
            gate: Arc::new(Mutex::new(FetchGate {
                datastore: datastore.clone(),
                metadata: metadata.clone(),
                bootstrap: bootstrap_root.clone(),
                started,
                limits: limits.clone(),
                progress: shared_progress.clone(),
            })),
            sink: sink.clone(),
        })
    } else {
        loader.transport(tough::FilesystemTransport)
    };
    let loaded = loader
        .expiration_enforcement(tough::ExpirationEnforcement::Safe)
        .limits(tough::Limits {
            max_root_size: limits.metadata_file_bytes,
            max_targets_size: limits.metadata_file_bytes,
            max_timestamp_size: limits.metadata_file_bytes,
            max_snapshot_size: limits.metadata_file_bytes,
            max_root_updates: limits.root_updates as u64,
        })
        .datastore(&datastore)
        .load()
        .await;
    // Tough writes each successfully authenticated step before attempting the next one.
    // Inspect that private datastore even when load() failed, and reauthenticate before promotion.
    take_shared_progress(&shared_progress, progress)?;
    let harvested = harvest_progress(
        &datastore,
        &metadata,
        &bootstrap_root,
        started,
        &limits,
        progress,
    );
    update_shared_progress(progress, &shared_progress)?;
    harvested?;
    if let Some(message) = sink.as_ref().and_then(|sink| sink.failure()) {
        return fail(format!("durable fetch gate: {message}"));
    }
    let repo = loaded.map_err(|e| TufError(format!("TUF metadata verification: {e}")))?;
    MetadataLengthCheck {
        snapshot: &repo.snapshot().signed,
        metadata: &metadata,
        consistent: repo.root().signed.consistent_snapshot,
        limits: &limits,
        count: 0,
    }
    .check(&repo.targets().signed, TARGETS_ROLE, 0)?;
    let role_versions: BTreeMap<_, _> = repo
        .snapshot()
        .signed
        .meta
        .iter()
        .map(|(name, value)| (name.clone(), value.version.get()))
        .collect();
    if role_versions.len() > limits.roles {
        return fail("snapshot role count exceeds limit");
    }
    if let Some(old) = &previous {
        if repo.timestamp().signed.version.get() < old.state.timestamp_version
            || repo.snapshot().signed.version.get() < old.state.snapshot_version
        {
            return fail("timestamp or snapshot rollback");
        }
        for (role, floor) in &old.state.role_versions {
            if role_versions
                .get(role)
                .is_none_or(|version| version < floor)
            {
                return fail(format!("role rollback or removal: {role}"));
            }
        }
    }
    let start_root = parse_root_version(current)?;
    let final_root = repo.root().signed.version.get();
    for version in start_root + 1..=final_root {
        let bytes = fs::read(metadata.join(versioned_name(version, ROOT_METADATA)))?;
        roots.push(bytes);
    }
    validate_root_chain(&roots, &bootstrap_root, &limits)?;
    let name = TargetName::new(&target_name).map_err(|e| TufError(e.to_string()))?;
    let target = repo
        .targets()
        .signed
        .find_target(&name, false)
        .map_err(|e| TufError(format!("target authorization: {e}")))?;
    if target.length > limits.target_bytes {
        return fail("signed target length exceeds limit");
    }
    if let Some(fetch) = deferred {
        // Use the same authorized entry as read_target. Preserve the network
        // client's staging-failure checkpoint and the normal snapshot limits.
        if let Err(error) = fetch.stage(&targets_dir, &target_name, target.hashes.sha256.as_ref()) {
            *progress = previous;
            return Err(error);
        }
        snapshot_tree(&targets_dir, &targets, &limits, false, &mut files)?;
    }
    let stream = repo.read_target(&name).await;
    take_shared_progress(&shared_progress, progress)?;
    let refreshed = refresh_progress_clock(&datastore, &limits, progress);
    update_shared_progress(progress, &shared_progress)?;
    refreshed?;
    let bytes = stream
        .map_err(|e| TufError(e.to_string()))?
        .ok_or_else(|| TufError("target not found".into()))?
        .into_vec()
        .await;
    let harvested = harvest_progress(
        &datastore,
        &metadata,
        &bootstrap_root,
        started,
        &limits,
        progress,
    );
    update_shared_progress(progress, &shared_progress)?;
    harvested?;
    let bytes = bytes.map_err(|e| TufError(format!("target verification: {e}")))?;
    if bytes.len() as u64 != target.length {
        return fail("target length differs from signed length");
    }
    let now = jiff::Timestamp::now();
    let last_clock: jiff::Timestamp =
        serde_json::from_slice(&fs::read(datastore.join(TOUGH_CLOCK_SAMPLE))?)
            .map_err(|e| TufError(format!("invalid private clock sample: {e}")))?;
    let progress_time: jiff::Timestamp = progress
        .as_ref()
        .expect("initialized progress")
        .state
        .verified_at
        .parse()
        .map_err(|_| TufError("invalid progress time".into()))?;
    if now < started || now < last_clock || now < progress_time {
        return fail("system clock moved backward during verification");
    }
    for expiry in [
        repo.root().signed.expires,
        repo.timestamp().signed.expires,
        repo.snapshot().signed.expires,
    ] {
        if now >= expiry {
            return fail("metadata expired during target verification");
        }
    }
    check_targets_expiry(&repo.targets().signed, now, 0, &mut 0, &limits)?;
    let verified_at = now.to_string();
    let versions = MetadataVersions {
        root: final_root,
        timestamp: repo.timestamp().signed.version.get(),
        snapshot: repo.snapshot().signed.version.get(),
        roles: role_versions.clone(),
    };
    let state = State {
        schema_version: CHECKPOINT_SCHEMA_VERSION,
        repository_id,
        bootstrap_sha256,
        roots,
        timestamp_version: repo.timestamp().signed.version.get(),
        snapshot_version: repo.snapshot().signed.version.get(),
        role_versions,
        verified_at: verified_at.clone(),
    };
    let checkpoint = make_checkpoint(state, &limits)?;
    Ok(VerifiedUpdate {
        length: target.length,
        sha256: hash(&bytes),
        bytes,
        target_name,
        custom: target
            .custom
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        metadata: versions,
        checkpoint,
        verified_at,
    })
}

struct FetchGate {
    datastore: PathBuf,
    metadata: PathBuf,
    bootstrap: Vec<u8>,
    started: jiff::Timestamp,
    limits: Limits,
    progress: SharedProgress,
}

type SharedProgress = Arc<Mutex<Option<Checkpoint>>>;
fn take_shared_progress(
    shared: &SharedProgress,
    progress: &mut Option<Checkpoint>,
) -> Result<(), TufError> {
    *progress = shared
        .lock()
        .map_err(|_| TufError("shared progress lock poisoned".into()))?
        .clone();
    Ok(())
}
fn update_shared_progress(
    progress: &Option<Checkpoint>,
    shared: &SharedProgress,
) -> Result<(), TufError> {
    *shared
        .lock()
        .map_err(|_| TufError("shared progress lock poisoned".into()))? = progress.clone();
    Ok(())
}

#[derive(Clone)]
struct GatedFilesystem {
    gate: Arc<Mutex<FetchGate>>,
    sink: Arc<dyn ProgressSink>,
}
impl std::fmt::Debug for GatedFilesystem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GatedFilesystem")
            .finish_non_exhaustive()
    }
}

#[tough::async_trait]
impl tough::Transport for GatedFilesystem {
    async fn fetch(&self, url: Url) -> Result<tough::TransportStream, tough::TransportError> {
        let gated = (|| {
            let sink = &self.sink;
            if let Some(message) = sink.failure() {
                return fail(message);
            }
            let mut gate = self
                .gate
                .lock()
                .map_err(|_| TufError("fetch gate lock poisoned".into()))?;
            let FetchGate {
                datastore,
                metadata,
                bootstrap,
                started,
                limits,
                progress,
            } = &mut *gate;
            let mut progress = progress
                .lock()
                .map_err(|_| TufError("shared progress lock poisoned".into()))?;
            let harvested = harvest_progress(
                datastore,
                metadata,
                bootstrap,
                *started,
                limits,
                &mut progress,
            );
            // Harvest may advance a valid prefix and then fail. Sync that prefix first;
            // never mistake an in-memory checkpoint for a successful persistence operation.
            let committed = if let Some(checkpoint) = progress.as_ref() {
                sink.commit(checkpoint)
            } else {
                Ok(())
            };
            if let Err(error) = committed {
                sink.latch(error.to_string());
            }
            if let Err(error) = harvested {
                sink.latch(error.to_string());
            }
            if let Some(message) = sink.failure() {
                return fail(message);
            }
            #[cfg(test)]
            sink.observe_fetch(&url);
            Ok(())
        })();
        if let Err(error) = gated {
            // Tough's root loader swallows fetch errors as a missing next root. The
            // shared latch, checked on every fetch and on outer completion, is mandatory.
            self.sink.latch(error.to_string());
            return Err(tough::TransportError::new_with_cause(
                tough::TransportErrorKind::Other,
                url,
                error,
            ));
        }
        tough::Transport::fetch(&tough::FilesystemTransport, url).await
    }
}

fn validate_limits(l: &Limits) -> Result<(), TufError> {
    if !binding::tuf_validate_limits(
        l.metadata_file_bytes,
        l.metadata_total_bytes,
        l.target_bytes,
        l.targets_total_bytes,
        l.files as u64,
        l.directory_depth as u64,
        l.json_depth as u64,
        l.roles as u64,
        l.root_updates as u64,
        l.checkpoint_bytes as u64,
    ) {
        return fail("invalid resource limits");
    }
    Ok(())
}

fn make_checkpoint(mut state: State, limits: &Limits) -> Result<Checkpoint, TufError> {
    state.schema_version = CHECKPOINT_SCHEMA_VERSION;
    let checkpoint = Checkpoint {
        checksum: state_checksum(&state)?,
        state,
    };
    if checkpoint.to_json()?.len() > limits.checkpoint_bytes {
        return fail("result checkpoint exceeds limit");
    }
    Ok(checkpoint)
}

/// The widest `verified_at` a checkpoint can carry, used to size its wire budget.
const LATEST_VERIFIED_AT: &str = "9999-12-31T23:59:59.999999999Z";

// Tough reserializes accepted metadata, so a private copy may outgrow its source file.
const PRIVATE_METADATA_EXPANSION: u64 = 4;
const PRIVATE_METADATA_SLACK_BYTES: u64 = 1024;

/// Reserve enough wire space for every root/floor this immutable snapshot could authenticate.
/// This runs before Tough, so a later accepted step cannot exceed the configured return budget.
fn reserve_checkpoint_budget(
    metadata: &Path,
    previous: &State,
    limits: &Limits,
) -> Result<(), TufError> {
    let mut upper = previous.clone();
    let current_root = parse_root_version(upper.roots.last().expect("validated root chain"))?;
    for entry in fs::read_dir(metadata)? {
        let path = entry?.path();
        if let Some(version) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(ROOT_METADATA))
            .and_then(|n| n.strip_suffix(VERSION_SEPARATOR))
            .and_then(|n| n.parse::<u64>().ok())
            && version > current_root
        {
            upper.roots.push(fs::read(&path)?);
        }
        let value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path)?).map_err(|e| TufError(e.to_string()))?;
        if value["signed"]["_type"] == SNAPSHOT_TYPE
            && let Some(meta) = value["signed"]["meta"].as_object()
        {
            for name in meta.keys() {
                upper.role_versions.insert(name.clone(), u64::MAX);
            }
        }
    }
    if upper.roots.len() > limits.root_updates || upper.role_versions.len() > limits.roles {
        return fail("prospective checkpoint collection limit exceeded");
    }
    for value in upper.role_versions.values_mut() {
        *value = u64::MAX;
    }
    upper.timestamp_version = u64::MAX;
    upper.snapshot_version = u64::MAX;
    upper.verified_at = LATEST_VERIFIED_AT.into();
    make_checkpoint(upper, limits).map(|_| ())
}

fn private_file(path: &Path, limits: &Limits) -> Result<Option<Vec<u8>>, TufError> {
    match fs::File::open(path) {
        Ok(file) => {
            let mut bytes = Vec::new();
            // Tough reserializes accepted metadata. Allow bounded encoding overhead here;
            // original repository files already passed the strict source-file ceiling.
            let ceiling = limits
                .metadata_file_bytes
                .saturating_mul(PRIVATE_METADATA_EXPANSION)
                .saturating_add(PRIVATE_METADATA_SLACK_BYTES);
            file.take(ceiling.saturating_add(1))
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > ceiling {
                return fail("private metadata exceeds limit");
            }
            Ok(Some(bytes))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn refresh_progress_clock(
    datastore: &Path,
    limits: &Limits,
    progress: &mut Option<Checkpoint>,
) -> Result<(), TufError> {
    let bytes = private_file(&datastore.join(TOUGH_CLOCK_SAMPLE), limits)?
        .ok_or_else(|| TufError("missing private clock sample".into()))?;
    let sampled: jiff::Timestamp = serde_json::from_slice(&bytes)
        .map_err(|e| TufError(format!("invalid private clock sample: {e}")))?;
    let mut state = progress
        .as_ref()
        .expect("initialized progress")
        .state
        .clone();
    let old: jiff::Timestamp = state
        .verified_at
        .parse()
        .map_err(|_| TufError("invalid progress time".into()))?;
    let now = jiff::Timestamp::now();
    state.verified_at = old.max(sampled).max(now).to_string();
    *progress = Some(make_checkpoint(state, limits)?);
    if now < old || now < sampled {
        return fail("system clock moved backward during verification");
    }
    Ok(())
}

fn harvest_progress(
    datastore: &Path,
    metadata: &Path,
    bootstrap: &[u8],
    started: jiff::Timestamp,
    limits: &Limits,
    progress: &mut Option<Checkpoint>,
) -> Result<(), TufError> {
    let clock_result = refresh_progress_clock(datastore, limits, progress);
    let Some(root_bytes) = private_file(&datastore.join(ROOT_METADATA), limits)? else {
        return clock_result;
    };
    let persisted_root = bounded_root(&root_bytes, limits)?;
    let mut state = progress
        .as_ref()
        .expect("initialized progress")
        .state
        .clone();
    let old_root = parse_root(state.roots.last().expect("validated root chain"))?;
    if persisted_root.signed.version < old_root.signed.version {
        return fail("private root version rollback");
    }
    for version in old_root.signed.version.get() + 1..=persisted_root.signed.version.get() {
        let bytes = private_file(
            &metadata.join(versioned_name(version, ROOT_METADATA)),
            limits,
        )?
        .ok_or_else(|| TufError("missing authenticated root chain member".into()))?;
        state.roots.push(bytes);
    }
    validate_root_chain(&state.roots, bootstrap, limits)?;
    if parse_root(state.roots.last().expect("validated root chain"))? != persisted_root {
        return fail("private root does not match authenticated chain");
    }
    // Root authentication survives expiry or any subsequent metadata failure.
    *progress = Some(make_checkpoint(state.clone(), limits)?);
    let Some(timestamp_bytes) = private_file(&datastore.join(TIMESTAMP_METADATA), limits)? else {
        return clock_result;
    };
    let timestamp: Signed<Timestamp> = serde_json::from_slice(&timestamp_bytes)
        .map_err(|e| TufError(format!("invalid private timestamp: {e}")))?;
    persisted_root
        .signed
        .verify_role(&timestamp)
        .map_err(|e| TufError(format!("private timestamp authentication: {e}")))?;
    let pin = timestamp
        .signed
        .meta
        .get(SNAPSHOT_METADATA)
        .ok_or_else(|| TufError("private timestamp lacks snapshot pin".into()))?;
    if timestamp.signed.meta.len() != 1 || timestamp.signed.expires < started {
        return fail("invalid accepted timestamp metadata");
    }
    if timestamp.signed.version.get() < state.timestamp_version
        || pin.version.get() < state.snapshot_version
    {
        return fail("timestamp or pinned snapshot rollback");
    }
    state.timestamp_version = timestamp.signed.version.get();
    // A verified timestamp already authenticates this snapshot version floor even when its body
    // cannot be retrieved or verified. Do not wait for a complete snapshot before retaining it.
    state.snapshot_version = pin.version.get();
    *progress = Some(make_checkpoint(state.clone(), limits)?);
    let Some(snapshot_bytes) = private_file(&datastore.join(SNAPSHOT_METADATA), limits)? else {
        return clock_result;
    };
    let snapshot: Signed<Snapshot> = serde_json::from_slice(&snapshot_bytes)
        .map_err(|e| TufError(format!("invalid private snapshot: {e}")))?;
    persisted_root
        .signed
        .verify_role(&snapshot)
        .map_err(|e| TufError(format!("private snapshot authentication: {e}")))?;
    if snapshot.signed.version != pin.version
        || snapshot.signed.expires < started
        || !snapshot.signed.meta.contains_key(TARGETS_METADATA)
    {
        return fail("invalid accepted snapshot metadata");
    }
    let name = if persisted_root.signed.consistent_snapshot {
        versioned_name(pin.version, SNAPSHOT_METADATA)
    } else {
        SNAPSHOT_METADATA.into()
    };
    let original = private_file(&metadata.join(name), limits)?
        .ok_or_else(|| TufError("missing pinned snapshot source".into()))?;
    let original_snapshot: Signed<Snapshot> = serde_json::from_slice(&original)
        .map_err(|e| TufError(format!("invalid pinned snapshot source: {e}")))?;
    if pin
        .length
        .is_some_and(|length| original.len() as u64 != length)
    {
        return fail("metadata length differs from signed pin: snapshot.json");
    }
    if original_snapshot != snapshot
        || pin
            .hashes
            .as_ref()
            .is_some_and(|hashes| hash(&original) != hex_digest(hashes.sha256.as_ref()))
    {
        return fail("private snapshot source pin mismatch");
    }
    let floors: BTreeMap<_, _> = snapshot
        .signed
        .meta
        .iter()
        .map(|(name, meta)| (name.clone(), meta.version.get()))
        .collect();
    if floors.len() > limits.roles {
        return fail("snapshot role count exceeds limit");
    }
    for (name, floor) in &state.role_versions {
        if floors.get(name).is_none_or(|version| version < floor) {
            return fail(format!("role rollback or removal: {name}"));
        }
    }
    state.role_versions = floors;
    *progress = Some(make_checkpoint(state, limits)?);
    clock_result
}

struct MetadataLengthCheck<'a> {
    snapshot: &'a Snapshot,
    metadata: &'a Path,
    consistent: bool,
    limits: &'a Limits,
    count: usize,
}
impl MetadataLengthCheck<'_> {
    fn check(&mut self, targets: &Targets, role_name: &str, depth: usize) -> Result<(), TufError> {
        self.count += 1;
        if depth > self.limits.directory_depth || self.count > self.limits.roles {
            return fail("metadata length traversal exceeds limit");
        }
        let key = role_metadata_name(role_name);
        let pin = self
            .snapshot
            .meta
            .get(&key)
            .ok_or_else(|| TufError(format!("missing snapshot role pin: {key}")))?;
        if let Some(length) = pin.length {
            // Match Tough's role-name escaping while retaining escapes in the filesystem filename.
            let encoded = percent_encode_role(role_name);
            let filename = if self.consistent {
                versioned_name(pin.version, &role_metadata_name(&encoded))
            } else {
                role_metadata_name(&encoded)
            };
            let bytes = private_file(&self.metadata.join(filename), self.limits)?
                .ok_or_else(|| TufError(format!("missing loaded metadata source: {key}")))?;
            if bytes.len() as u64 != length {
                return fail(format!("metadata length differs from signed pin: {key}"));
            }
        }
        if let Some(delegations) = &targets.delegations {
            for role in &delegations.roles {
                if let Some(child) = &role.targets {
                    self.check(&child.signed, &role.name, depth + 1)?;
                }
            }
        }
        Ok(())
    }
}

fn hex_digest(bytes: &[u8]) -> String {
    const HEX_PAIR_STRIDE: usize = 2;
    let mut out = vec![0u8; bytes.len() * HEX_PAIR_STRIDE];
    binding::tuf_hex_digest(bytes, &mut out);
    String::from_utf8(out).unwrap_or_default()
}
fn validate_checkpoint(
    old: &Checkpoint,
    repository: &str,
    bootstrap_hash: &str,
    bootstrap: &[u8],
    limits: &Limits,
) -> Result<(), TufError> {
    let wire_len = old.to_json()?.len() as u64;
    if !binding::tuf_check_checkpoint_invariants(
        wire_len,
        limits.checkpoint_bytes as u64,
        u64::from(old.state.schema_version),
        old.state.timestamp_version,
        old.state.snapshot_version,
        old.state.role_versions.len() as u64,
        limits.roles as u64,
        old.state.role_versions.values().any(|x| *x == 0),
        old.state.role_versions.contains_key(TARGETS_METADATA),
    ) || old.state.repository_id != repository
        || old.state.bootstrap_sha256 != bootstrap_hash
        || old.checksum != state_checksum(&old.state)?
    {
        return fail("corrupt or mismatched checkpoint");
    }
    validate_root_chain(&old.state.roots, bootstrap, limits)
}
fn validate_root_chain(
    roots: &[Vec<u8>],
    bootstrap: &[u8],
    limits: &Limits,
) -> Result<(), TufError> {
    const ROOT_CHAIN_OK: u64 = 0;
    const ROOT_CHAIN_INVALID: u64 = 1;
    let head_matches = roots
        .first()
        .is_some_and(|head| head.as_slice() == bootstrap);
    let tail_lens: Vec<u64> = roots.iter().skip(1).map(|r| r.len() as u64).collect();
    match binding::tuf_check_root_chain_bounds(
        roots.len() as u64,
        limits.root_updates as u64,
        head_matches,
        &tail_lens,
        limits.metadata_file_bytes,
    ) {
        ROOT_CHAIN_OK => {}
        ROOT_CHAIN_INVALID => return fail("invalid checkpoint root chain"),
        _ => return fail("checkpoint root exceeds limit"),
    }
    bound_json_bytes(bootstrap, limits, "invalid root JSON")?;
    let mut old = verify_trusted_root(bootstrap)?;
    for bytes in &roots[1..] {
        bound_json_bytes(bytes, limits, "invalid root JSON")?;
        old = verify_root_update(&old, bytes)?;
    }
    Ok(())
}
fn directory_url(path: &Path) -> Result<Url, TufError> {
    use tough::SafeUrlPath;
    let url =
        Url::from_directory_path(path).map_err(|_| TufError("invalid directory URL".into()))?;
    if url.safe_url_filepath() != path {
        return fail(
            "unsupported temporary staging path: Tough file transport preserves URL escapes; configure an ASCII temporary directory without spaces or percent characters",
        );
    }
    Ok(url)
}

const EXPIRY_OK: u64 = 0;
const EXPIRY_LIMIT: u64 = 1;
const EXPIRY_DEPTH_SHIFT: u32 = 1;
const STACK_EXPIRY_NODES: usize = 16;

enum ExpiryWords {
    Stack {
        buf: [u64; STACK_EXPIRY_NODES],
        len: usize,
    },
    Heap(Vec<u64>),
}

impl ExpiryWords {
    #[inline]
    fn new() -> Self {
        Self::Stack {
            buf: [0; STACK_EXPIRY_NODES],
            len: 0,
        }
    }

    #[inline]
    fn push(&mut self, word: u64) {
        match self {
            Self::Stack { buf, len } => {
                if *len < STACK_EXPIRY_NODES {
                    buf[*len] = word;
                    *len += 1;
                } else {
                    let mut vec = Vec::with_capacity(STACK_EXPIRY_NODES * SPILL_GROWTH);
                    vec.extend_from_slice(&buf[..]);
                    vec.push(word);
                    *self = Self::Heap(vec);
                }
            }
            Self::Heap(vec) => vec.push(word),
        }
    }

    #[inline]
    fn as_slice(&self) -> &[u64] {
        match self {
            Self::Stack { buf, len } => &buf[..*len],
            Self::Heap(vec) => vec.as_slice(),
        }
    }
}

fn pack_targets_expiry(
    targets: &Targets,
    now: jiff::Timestamp,
    depth: usize,
    words: &mut ExpiryWords,
) {
    let packed = ((depth as u64) << EXPIRY_DEPTH_SHIFT) | u64::from(now >= targets.expires);
    words.push(packed);
    if let Some(delegations) = &targets.delegations {
        for role in &delegations.roles {
            if let Some(child) = &role.targets {
                pack_targets_expiry(&child.signed, now, depth + 1, words);
            }
        }
    }
}

fn check_targets_expiry(
    targets: &Targets,
    now: jiff::Timestamp,
    depth: usize,
    _count: &mut usize,
    limits: &Limits,
) -> Result<(), TufError> {
    let mut words = ExpiryWords::new();
    pack_targets_expiry(targets, now, depth, &mut words);
    match binding::tuf_check_targets_expiry(
        words.as_slice(),
        limits.directory_depth as u64,
        limits.roles as u64,
    ) {
        EXPIRY_OK => Ok(()),
        EXPIRY_LIMIT => fail("delegation traversal limit exceeded"),
        _ => fail("targets or delegation expired during verification"),
    }
}

fn snapshot_tree(
    source: &Path,
    output: &Path,
    limits: &Limits,
    metadata: bool,
    files: &mut usize,
) -> Result<(), TufError> {
    // Reject existing symlink ancestors as well as leaf links. Callers must prevent concurrent
    // replacement of directory ancestors while the private snapshot is being constructed.
    let source = if source.is_absolute() {
        source.to_path_buf()
    } else {
        std::env::current_dir()?.join(source)
    };
    if source
        .components()
        .any(|component| component == std::path::Component::ParentDir)
    {
        return fail("repository directory contains parent traversal");
    }
    for (index, ancestor) in source.ancestors().enumerate() {
        // The source directory itself must never be a link. A proper ancestor may be one only
        // when it is a system-managed link such as macOS's `/var -> private/var`.
        if is_link(&fs::symlink_metadata(ancestor)?)
            && (index == 0 || !trusted_system_link(ancestor)?)
        {
            return fail("symlink directory ancestor");
        }
    }
    let mut total = 0;
    copy_directory(&source, output, limits, metadata, files, &mut total, 0)
}
/// The superuser's uid.
#[cfg(unix)]
const ROOT_UID: u32 = 0;
/// Group- and world-write permission bits.
#[cfg(unix)]
const GROUP_OTHER_WRITE_BITS: u32 = 0o022;
/// Returns whether `link` is a symlink an unprivileged process cannot create or replace: the
/// link and its parent directory are owned by root, and the parent is not group- or
/// world-writable. This admits operating-system links such as macOS's `/var`, `/tmp` and `/etc`
/// while still rejecting links planted in caller-writable directories.
#[cfg(unix)]
fn trusted_system_link(link: &Path) -> Result<bool, TufError> {
    use std::os::unix::fs::MetadataExt;
    let Some(parent) = link.parent() else {
        return Ok(false);
    };
    let info = fs::symlink_metadata(link)?;
    let parent_info = fs::symlink_metadata(parent)?;
    Ok(info.uid() == ROOT_UID
        && parent_info.is_dir()
        && !is_link(&parent_info)
        && parent_info.uid() == ROOT_UID
        && parent_info.mode() & GROUP_OTHER_WRITE_BITS == 0)
}
#[cfg(not(unix))]
fn trusted_system_link(_link: &Path) -> Result<bool, TufError> {
    Ok(false)
}
fn is_link(info: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    info.file_type().is_symlink()
}
fn copy_directory(
    source: &Path,
    output: &Path,
    limits: &Limits,
    metadata: bool,
    files: &mut usize,
    total: &mut u64,
    depth: usize,
) -> Result<(), TufError> {
    if depth > limits.directory_depth {
        return fail("directory depth exceeds limit");
    }
    let info = fs::symlink_metadata(source)?;
    if !info.is_dir() || is_link(&info) {
        return fail("snapshot source must be a real directory");
    }
    fs::create_dir(output)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        *files += 1;
        if *files > limits.files {
            return fail("repository entry count exceeds limit");
        }
        if is_link(&fs::symlink_metadata(entry.path())?) {
            return fail("symlink in repository snapshot");
        }
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| TufError("non-UTF8 repository filename".into()))?;
        if !safe_component(name) {
            return fail("unsafe repository filename");
        }
        if kind.is_dir() {
            if metadata {
                return fail("metadata directory must be flat");
            }
            copy_directory(
                &entry.path(),
                &output.join(name),
                limits,
                metadata,
                files,
                total,
                depth + 1,
            )?;
        } else if kind.is_file() {
            let ceiling = if metadata {
                limits.metadata_file_bytes
            } else {
                limits.target_bytes
            };
            let mut options = fs::OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
                options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
            }
            let file = options.open(entry.path())?;
            let opened = file.metadata()?;
            if !opened.is_file() || is_link(&opened) {
                return fail("repository entry is not a regular file");
            }
            let mut bytes = Vec::new();
            file.take(ceiling.saturating_add(1))
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > ceiling {
                return fail("repository file exceeds limit");
            }
            *total = total
                .checked_add(bytes.len() as u64)
                .ok_or_else(|| TufError("snapshot size overflow".into()))?;
            if *total
                > if metadata {
                    limits.metadata_total_bytes
                } else {
                    limits.targets_total_bytes
                }
            {
                return fail("repository total bytes exceed limit");
            }
            fs::write(output.join(name), bytes)?;
        } else {
            return fail("nonregular repository entry");
        }
    }
    Ok(())
}

fn preflight_metadata(directory: &Path, limits: &Limits) -> Result<(), TufError> {
    let mut roles = 0;
    let mut graph: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != METADATA_EXTENSION) {
            return fail("metadata contains a non-JSON file");
        }
        let raw = fs::read(&path)?;
        bound_json_bytes(&raw, limits, "invalid metadata JSON")?;
        let value: serde_json::Value = serde_json::from_slice(&raw)
            .map_err(|e| TufError(format!("invalid metadata JSON: {e}")))?;
        let signed = value
            .get("signed")
            .ok_or_else(|| TufError("metadata missing signed object".into()))?;
        if let Some(delegations) = signed
            .get("delegations")
            .and_then(|v| v.get("roles"))
            .and_then(|v| v.as_array())
        {
            roles += delegations.len();
            if roles > limits.roles {
                return fail("delegation count exceeds limit");
            }
            let stem = path
                .file_stem()
                .and_then(|name| name.to_str())
                .ok_or_else(|| TufError("invalid metadata filename".into()))?;
            // A numeric prefix may be part of a role name (non-consistent snapshots),
            // or a consistent-snapshot version. Conservatively attach both aliases;
            // dropping the raw name would disconnect genuine outgoing graph edges.
            let mut stems = vec![stem];
            if let Some((version, name)) = stem.split_once(VERSION_SEPARATOR)
                && version.parse::<u64>().is_ok()
            {
                stems.push(name);
            }
            let names: Result<Vec<_>, _> = stems.into_iter().map(percent_decode_role).collect();
            let names = names?;
            for role in delegations {
                let child = role
                    .get("name")
                    .and_then(|name| name.as_str())
                    .ok_or_else(|| TufError("invalid delegated role name".into()))?;
                for name in &names {
                    graph
                        .entry(name.clone())
                        .or_default()
                        .push(child.to_owned());
                }
            }
        }
        for key in ["targets", "meta", "keys"] {
            if signed
                .get(key)
                .and_then(|v| v.as_object())
                .is_some_and(|map| map.len() > limits.files)
            {
                return fail("metadata collection exceeds limit");
            }
        }
    }
    check_graph_depth_port(&graph, limits)
}

// Adjacency words of `tuf_check_graph_depth`: the node count, then per node its child
// count and child ids (a capacity hint assumes one child each).
const GRAPH_HEAD_WORDS: usize = 1;
const GRAPH_NODE_WORDS_HINT: usize = 2;

fn check_graph_depth_port(
    graph: &BTreeMap<String, Vec<String>>,
    limits: &Limits,
) -> Result<(), TufError> {
    if graph.is_empty() {
        return Ok(());
    }
    let mut ids: HashMap<&str, u64> = HashMap::with_capacity(graph.len());
    for (idx, name) in graph.keys().enumerate() {
        ids.insert(name.as_str(), idx as u64);
    }
    let node_count = graph.len() as u64;
    let mut adj_words = Vec::with_capacity(GRAPH_HEAD_WORDS + graph.len() * GRAPH_NODE_WORDS_HINT);
    adj_words.push(node_count);
    for children in graph.values() {
        adj_words.push(children.len() as u64);
        for child in children {
            adj_words.push(ids.get(child.as_str()).copied().unwrap_or(node_count));
        }
    }
    let budget = (limits.roles as u64).saturating_mul(limits.roles as u64);
    match binding::tuf_check_graph_depth(&adj_words, limits.directory_depth as u64, budget) {
        GRAPH_OK => Ok(()),
        GRAPH_BUDGET => fail("delegation graph work limit exceeded"),
        _ => fail("delegation graph depth or cycle exceeds policy"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;
    use tough::schema::DelegatedRole;

    #[test]
    fn escaped_checkpoint_strings_match_serde_across_stack_and_spill() {
        for count in [1, CK_STACK_ROLES_MAX + 1] {
            let roles = (0..count)
                .map(|i| format!(r#""role\u002f{i}\t\\\"":{i}"#))
                .collect::<Vec<_>>()
                .join(",");
            let wire = format!(
                r#"{{"st\u0061te":{{"schema_version":1,"repository_id":"\ud83d\ude80\u0000","bootstrap_sha256":"abc","roots":[[1,2]],"timestamp_version":1,"snapshot_version":1,"role_versions":{{{roles}}},"verified_at":"test"}},"checksum":"abc\n"}}"#
            );
            let oracle: CheckpointWire = serde_json::from_str(&wire).unwrap();
            let actual = Checkpoint::from_json(wire.as_bytes(), &Limits::default()).unwrap();
            assert_eq!(actual.checksum, oracle.checksum);
            assert_eq!(
                serde_json::to_value(actual.state).unwrap(),
                serde_json::to_value(oracle.state).unwrap()
            );
            for bad in [r#"\ud800"#, r#"\udc00"#, r#"\q"#, r#"\u00"#] {
                let malformed = wire.replace(r#"\ud83d\ude80"#, bad);
                assert!(Checkpoint::from_json(malformed.as_bytes(), &Limits::default()).is_err());
            }
        }
    }

    #[test]
    fn delegation_scopes_match_tough() {
        use tough::schema::Delegations;
        let compare = |name: &str, pattern: &str, prefix: bool| {
            let field = if prefix {
                "path_hash_prefixes"
            } else {
                "paths"
            };
            let role: DelegatedRole = serde_json::from_value(serde_json::json!({
                "name":"packages","keyids":[],"threshold":1,
                (field):[pattern],"terminating":false
            }))
            .unwrap();
            let mut delegations = Delegations::new();
            delegations.roles.push(role);
            let expected = delegations.target_is_delegated(&TargetName::new(name).unwrap());
            assert_eq!(
                binding::tuf_scope_matches(name, pattern.as_bytes(), prefix),
                expected,
                "name={name:?}, pattern={pattern:?}, prefix={prefix}"
            );
        };
        for name in [
            "file",
            "pkg/file",
            "pkg/a/file",
            "pkg/aa/b/file",
            "pkg/z.tar",
            "pkg/a.tar",
            "src/z.tar",
            "src/12.tar",
            "file-1",
            "file-0",
            "a+b",
        ] {
            for pattern in [
                "*",
                "**",
                "**/",
                "**/file",
                "pkg/*",
                "pkg/?",
                "pkg/*/file",
                "pkg/**/file",
                "pkg/**",
                "pkg/[a-z].tar",
                "pkg/[!a-c].tar",
                "pkg/[^x].tar",
                "{pkg,src}/*.tar",
                "{pkg,{src,lib}}/{a,z}.tar",
                "file-[1-9]",
                "file-?",
                "file{,-1}",
                "{pkg/,}file",
                "file{,}",
                "src/[0-9][0-9].tar",
                "a+b",
                "a\\+b",
                "file",
                "other",
                "*/*",
                "*?*?*",
            ] {
                compare(name, pattern, false);
            }
            let digest = sha256_hex(name.as_bytes());
            for size in 1..=digest.len() {
                compare(name, &digest[..size], true);
                compare(name, &digest[..size].to_ascii_uppercase(), true);
            }
        }
    }

    #[test]
    fn delegation_search_matches_tough_for_nested_scopes_and_termination() {
        const ROLES: usize = 4;
        const EDGES: usize = ROLES - 1;
        // Root delegates to A then B. A delegates to C. A terminating
        // miss in C must also prevent searching B at the root.
        let children: [&[usize]; ROLES] = [&[1, 2], &[3], &[], &[]];
        let name = TargetName::new("pkg/file").unwrap();
        let expiry = "2999-01-01T00:00:00Z".parse().unwrap();
        for present in 0..1usize << ROLES {
            for scopes in 0..1usize << EDGES {
                for stops in 0..1usize << EDGES {
                    let mut nodes = Vec::new();
                    let mut graph = Vec::new();
                    for (index, edges) in children.iter().enumerate() {
                        let mut node = Targets::new("1.0.0".into(), NonZeroU64::MIN, expiry);
                        let mut slot = 0;
                        if present & (1 << index) != 0 {
                            slot = index as u64 + 1;
                            node.add_target(
                                name.clone(),
                                serde_json::from_value(serde_json::json!({
                                    "length": slot, "hashes": {"sha256":"00".repeat(32)}
                                }))
                                .unwrap(),
                            );
                        }
                        graph.extend([slot, edges.len() as u64]);
                        for &child in *edges {
                            let bit = 1 << (child - 1);
                            let matches = scopes & bit != 0;
                            let terminating = stops & bit != 0;
                            let scope = if matches { "pkg/*" } else { "other/*" };
                            let selected =
                                binding::tuf_scope_matches("pkg/file", scope.as_bytes(), false);
                            graph.extend([child as u64, selected as u64, terminating as u64]);
                            let role: DelegatedRole = serde_json::from_value(serde_json::json!({
                                "name":child.to_string(),"keyids":[],"threshold":1,
                                "paths":[scope],"terminating":terminating
                            }))
                            .unwrap();
                            node.delegations.as_mut().unwrap().roles.push(role);
                        }
                        nodes.push(Some(node));
                    }
                    for (index, edges) in children.iter().enumerate().rev() {
                        for (edge, &child) in edges.iter().enumerate() {
                            let signed = nodes[child].take().unwrap();
                            let parent = nodes[index].as_mut().unwrap();
                            parent.delegations.as_mut().unwrap().roles[edge].targets =
                                Some(Signed {
                                    signed,
                                    signatures: vec![],
                                });
                        }
                    }
                    let expected = nodes[0]
                        .as_ref()
                        .unwrap()
                        .find_target(&name, false)
                        .map_or(0, |target| target.length);
                    assert_eq!(binding::tuf_find_target(&graph), expected, "{graph:?}");
                }
            }
        }
    }

    #[test]
    fn expiry_recheck_detects_delegation_expiring_after_initial_metadata_verification() {
        let expiry: jiff::Timestamp = "2030-01-01T00:00:00Z".parse().unwrap();
        let mut top = Targets::new(
            "1.0.0".into(),
            NonZeroU64::new(1).unwrap(),
            "2999-01-01T00:00:00Z".parse().unwrap(),
        );
        let mut role: DelegatedRole = serde_json::from_value(serde_json::json!({"name":"packages","keyids":[],"threshold":1,"paths":["*"],"terminating":true})).unwrap();
        role.targets = Some(Signed {
            signed: Targets::new("1.0.0".into(), NonZeroU64::new(1).unwrap(), expiry),
            signatures: vec![],
        });
        top.delegations.as_mut().unwrap().roles.push(role);
        let before = expiry - jiff::SignedDuration::from_secs(1);
        assert!(check_targets_expiry(&top, before, 0, &mut 0, &Limits::default()).is_ok());
        assert!(check_targets_expiry(&top, expiry, 0, &mut 0, &Limits::default()).is_err());
    }

    #[test]
    fn escaped_private_staging_paths_fail_with_explicit_transport_limit() {
        for prefix in ["space in staging-", "nonASCII-é-", "percent%-"] {
            let directory = tempfile::Builder::new().prefix(prefix).tempdir().unwrap();
            let error = directory_url(directory.path()).unwrap_err().to_string();
            assert!(
                error.contains("unsupported temporary staging path"),
                "{error}"
            );
        }
    }

    fn check_targets_expiry_reference(
        targets: &Targets,
        now: jiff::Timestamp,
        depth: usize,
        count: &mut usize,
        limits: &Limits,
    ) -> Result<(), TufError> {
        *count += 1;
        if depth > limits.directory_depth || *count > limits.roles {
            return fail("delegation traversal limit exceeded");
        }
        if now >= targets.expires {
            return fail("targets or delegation expired during verification");
        }
        if let Some(delegations) = &targets.delegations {
            for role in &delegations.roles {
                if let Some(child) = &role.targets {
                    check_targets_expiry_reference(&child.signed, now, depth + 1, count, limits)?;
                }
            }
        }
        Ok(())
    }

    fn next_u64(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        *seed
    }

    fn build_targets_tree(
        seed: &mut u64,
        depth: usize,
        max_depth: usize,
        now: jiff::Timestamp,
    ) -> Targets {
        let expired = next_u64(seed).is_multiple_of(7);
        let exp = if expired {
            now - jiff::SignedDuration::from_secs(1)
        } else {
            now + jiff::SignedDuration::from_secs(60)
        };
        let mut targets = Targets::new("1.0.0".into(), NonZeroU64::new(1).unwrap(), exp);
        if depth < max_depth {
            let n_roles = (next_u64(seed) % 3) as usize;
            for i in 0..n_roles {
                let mut role: DelegatedRole = serde_json::from_value(serde_json::json!({
                    "name": format!("role-{depth}-{i}"),
                    "keyids": [],
                    "threshold": 1,
                    "paths": ["*"],
                    "terminating": true
                }))
                .unwrap();
                if !next_u64(seed).is_multiple_of(4) {
                    role.targets = Some(Signed {
                        signed: build_targets_tree(seed, depth + 1, max_depth, now),
                        signatures: vec![],
                    });
                }
                targets.delegations.as_mut().unwrap().roles.push(role);
            }
        }
        targets
    }

    #[test]
    fn targets_expiry_matches_rust_reference() {
        let now: jiff::Timestamp = "2030-01-01T00:00:00Z".parse().unwrap();
        let mut seed = 0x70f_e491_u64;
        for case in 0..100 {
            let max_depth = (case % 4) + 1;
            let tree = build_targets_tree(&mut seed, 0, max_depth, now);
            let limits = Limits {
                directory_depth: (case % 3) + 1,
                roles: (case % 5) + 1,
                ..Limits::default()
            };
            let got =
                check_targets_expiry(&tree, now, 0, &mut 0, &limits).map_err(|e| e.to_string());
            let want = check_targets_expiry_reference(&tree, now, 0, &mut 0, &limits)
                .map_err(|e| e.to_string());
            assert_eq!(got, want, "case {case}");
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_targets_expiry() {
        const ITERS: usize = 500;
        const EPOCHS: usize = 15;
        let now: jiff::Timestamp = "2030-01-01T00:00:00Z".parse().unwrap();
        let mut seed = 0x1234_5678_9abc_def0_u64;
        let tree = build_targets_tree(&mut seed, 0, 3, now);
        let limits = Limits::default();
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(check_targets_expiry(
                std::hint::black_box(&tree),
                now,
                0,
                &mut 0,
                &limits,
            ));
        };
        let rust = || {
            let _ = std::hint::black_box(check_targets_expiry_reference(
                std::hint::black_box(&tree),
                now,
                0,
                &mut 0,
                &limits,
            ));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "tuf::check_targets_expiry port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    fn normalize_expires_reference(payload: Vec<u8>, raw: &str, ts: jiff::Timestamp) -> Vec<u8> {
        let normalized = expires_text(ts);
        if normalized == raw {
            return payload;
        }
        let field = expires_field(raw).into_bytes();
        let Some(at) = payload.windows(field.len()).position(|w| w == field) else {
            return payload;
        };
        let mut out = payload[..at].to_vec();
        out.extend_from_slice(expires_field(&normalized).as_bytes());
        out.extend_from_slice(&payload[at + field.len()..]);
        out
    }

    #[test]
    fn public_roles_preserve_expiry_payload_and_diagnostics() {
        for role in ["timestamp", "snapshot", "targets"] {
            for raw in [
                "2030-01-02T03:04:05Z",
                "20000229T1230+0530",
                "1969-12-31T23:59:59.123456789-08:30",
                "2024-02-29T12Z[UTC]",
                "2024-02-29T12:00:00+00:00:01",
                "2023-02-29T00:00:00Z",
                "not-a-time",
            ] {
                let mut signed = serde_json::json!({
                    "_type":role, "spec_version":"1.0.0", "version":1, "expires":raw
                });
                signed[if role == "targets" { "targets" } else { "meta" }] = serde_json::json!({});
                let doc = serde_json::to_vec(&serde_json::json!({"signed":signed,"signatures":[]}))
                    .unwrap();
                let result = if role == "targets" {
                    parse_targets_document(&doc).map(|t| (t.expires, t.payload))
                } else {
                    parse_meta_role(&doc).map(|t| (t.expires, t.payload))
                };
                match raw.parse::<jiff::Timestamp>() {
                    Ok(ts) => {
                        let canonical =
                            canonical_json(&serde_json::to_vec(&signed).unwrap()).unwrap();
                        let expected = normalize_expires_reference(canonical, raw, ts);
                        assert_eq!(result.unwrap(), (ts, expected), "{role} {raw}");
                    }
                    Err(err) => assert_eq!(
                        result.unwrap_err().0,
                        format!("invalid expiry: {err}"),
                        "{role} {raw}"
                    ),
                }
            }
        }
    }

    #[test]
    fn vesper_normalize_expires_matches_reference() {
        let ts: jiff::Timestamp = "2030-01-02T03:04:05.123000000Z".parse().unwrap();
        let cases = [
            (
                br#"{"_type":"root","expires":"2030-01-02T03:04:05.123000Z","version":1}"#.to_vec(),
                "2030-01-02T03:04:05.123000Z",
            ),
            (
                br#"{"_type":"root","expires":"2030-01-02T03:04:05.123Z","version":1}"#.to_vec(),
                "2030-01-02T03:04:05.123Z",
            ),
            (
                br#"{"_type":"root","version":1}"#.to_vec(),
                "2030-01-02T03:04:05.123000Z",
            ),
            (b"".to_vec(), "2030-01-02T03:04:05.123000Z"),
        ];
        for (payload, raw) in cases {
            assert_eq!(
                normalize_expires(payload.clone(), raw, ts),
                normalize_expires_reference(payload, raw, ts),
                "raw={raw}"
            );
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_normalize_expires() {
        const ITERS: usize = 2000;
        const EPOCHS: usize = 15;
        let ts: jiff::Timestamp = "2030-01-02T03:04:05.123000000Z".parse().unwrap();
        let raw = "2030-01-02T03:04:05.123000Z";
        let payload =
            br#"{"_type":"root","expires":"2030-01-02T03:04:05.123000Z","version":1}"#.to_vec();
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            std::hint::black_box(normalize_expires(
                std::hint::black_box(payload.clone()),
                raw,
                ts,
            ));
        };
        let rust = || {
            std::hint::black_box(normalize_expires_reference(
                std::hint::black_box(payload.clone()),
                raw,
                ts,
            ));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "tuf::normalize_expires port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    fn hex_digest_reference(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn vesper_hex_digest_matches_reference() {
        let cases: [&[u8]; 4] = [
            b"",
            b"\x00",
            b"\x01\x09\x0a\x0f\x10\x9f\xa0\xff",
            &[0x5a; 32],
        ];
        for bytes in cases {
            assert_eq!(hex_digest(bytes), hex_digest_reference(bytes));
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_hex_digest() {
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        let bytes = [0xab_u8; 32];
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            std::hint::black_box(hex_digest(std::hint::black_box(&bytes)));
        };
        let rust = || {
            std::hint::black_box(hex_digest_reference(std::hint::black_box(&bytes)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "tuf::hex_digest port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    fn expires_text_reference(ts: jiff::Timestamp) -> String {
        const MILLI: i32 = 1_000_000;
        const MICRO: i32 = 1_000;
        const MILLI_DIGITS: usize = 3;
        const MICRO_DIGITS: usize = 6;
        const NANO_DIGITS: usize = 9;
        let nanos = ts.subsec_nanosecond();
        let precision = if nanos == 0 {
            0
        } else if nanos % MILLI == 0 {
            MILLI_DIGITS
        } else if nanos % MICRO == 0 {
            MICRO_DIGITS
        } else {
            NANO_DIGITS
        };
        format!("{ts:.precision$}")
    }

    fn parse_time(text: &str) -> Option<jiff::Timestamp> {
        let mut instant = [0; 2];
        if !binding::tuf_parse_time(text.as_bytes(), &mut instant) {
            return None;
        }
        let [seconds, nanos] = instant;
        jiff::Timestamp::new(seconds as i64, i32::try_from(nanos).ok()?).ok()
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_public_root_time() {
        const ITERATIONS: usize = 5000;
        const SAMPLES: usize = 15;
        let inputs = [
            "2030-01-02T03:04:05Z",
            "1969-12-31T23:59:59.123456789-08:30",
            "20000229T1230+0530",
            "2024-02-29T12Z",
            "2024-02-29T12:00:00+01:02:03.5",
            "19691231T235959-000001,499999999",
            "-000004-02-29T12Z",
            "2024-02-29T12Z[Europe/Paris][u-ca=iso8601]",
        ];
        for text in inputs {
            assert_eq!(vesper_root_time(text).unwrap(), text.parse().unwrap());
        }
        let measure = |parse: fn(&str) -> Option<jiff::Timestamp>| {
            let start = std::time::Instant::now();
            for _ in 0..ITERATIONS {
                for text in inputs {
                    std::hint::black_box(parse(std::hint::black_box(text)).unwrap());
                }
            }
            start.elapsed().as_secs_f64()
        };
        let mut ratios = [0.0; SAMPLES];
        for ratio in &mut ratios {
            let a = measure(vesper_root_time);
            let b = measure(|s| s.parse().ok());
            let b2 = measure(|s| s.parse().ok());
            let a2 = measure(vesper_root_time);
            *ratio = (a + a2) / (b + b2);
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "tuf::public_root_time Vesper/Jiff {:.3}x",
            ratios[SAMPLES / 2]
        );
    }

    #[test]
    fn public_root_subminute_offsets_match_jiff() {
        for date in [
            "1969-12-31T23:59:59.999999999",
            "20240229T12",
            "9999-12-31T00:00:00",
        ] {
            for sign in ["+", "-"] {
                for offset in [
                    "23:59:59", "235959", "2400", "24:00", "25", "25:59", "25:59:59", "255959",
                    "26", "26:00:00", "00:00:00", "000000", "01:02:03", "010203", "01:60:00",
                    "01:02:60", "0102:03", "01:0203", "01020", "01:02:",
                ] {
                    for fraction in [
                        "",
                        ".0",
                        ".499999999",
                        ".5",
                        ",5",
                        ".999999999",
                        ".",
                        ".1234567890",
                        ".0x",
                    ] {
                        let text = format!("{date}{sign}{offset}{fraction}");
                        assert_eq!(
                            vesper_root_time(&text),
                            text.parse::<jiff::Timestamp>().ok(),
                            "{text}"
                        );
                        assert!(parse_time(&text).is_none(), "{text}");
                    }
                }
            }
        }
    }

    #[test]
    fn public_root_time_extended_years_and_annotations_match_jiff() {
        for year in [
            "0000", "2024", "-000000", "+000000", "-000001", "-000004", "+009999", "-009999",
            "-010000", "+010000", "+02024", "-0000001",
        ] {
            for date in [
                "-01-02T01:59:59Z",
                "-01-02T02:00:00Z",
                "-02-29T12:00:00Z",
                "0229T12Z",
                "1231T235959-05",
            ] {
                for suffix in [
                    "",
                    "[UTC]",
                    "[!America/New_York]",
                    "[Etc/GMT+1][u-ca=iso8601]",
                    "[+25]",
                    "[-2359]",
                    "[+25:59]",
                    "[+26]",
                    "[+00:00:01]",
                    "[x-v=foo-bar][y=1]",
                    "[!x=1]",
                    "[X=1]",
                    "[x=a--b]",
                    "[x=]",
                    "[UTC][UTC]",
                    "[x=1][UTC]",
                    "[a//b]",
                    "[1a]",
                    "[]",
                    "[UTC",
                    "[UTC]x",
                    "[A\nB]",
                ] {
                    let text = format!("{year}{date}{suffix}");
                    assert_eq!(
                        vesper_root_time(&text),
                        text.parse::<jiff::Timestamp>().ok(),
                        "{text}"
                    );
                    if year.starts_with(['+', '-']) || !suffix.is_empty() {
                        assert!(parse_time(&text).is_none(), "{text}");
                    }
                }
            }
        }
    }

    #[test]
    fn public_root_time_matches_jiff_without_extending_signed_metadata() {
        for date in [
            "1969-12-31",
            "19691231",
            "20000229",
            "19000229",
            "2024-04-31",
            "00000101",
            "99991231",
        ] {
            for sep in ["T", "t", " ", "_"] {
                for clock in [
                    "00",
                    "23:59",
                    "2359",
                    "23:59:59",
                    "235959",
                    "235960,9",
                    "12:00:00.000000001",
                    "235959.999999999",
                    "23:59:59,0000000000",
                    "24",
                    "23:60",
                    "23:5900",
                    "2359:00",
                    "12:00.1",
                    "12:",
                    "123",
                    "",
                ] {
                    for zone in [
                        "Z", "z", "+01", "-00", "+0530", "-08:30", "+23:59", "+01:60", "+01:",
                        "Zx", "",
                    ] {
                        let text = format!("{date}{sep}{clock}{zone}");
                        assert_eq!(
                            vesper_root_time(&text),
                            text.parse::<jiff::Timestamp>().ok(),
                            "{text}"
                        );
                    }
                }
            }
        }
        for text in [
            "20240101T12Z",
            "2024-01-01T123045,25+01",
            "2024-01-01T12:30+0530",
        ] {
            assert!(vesper_root_time(text).is_some(), "{text}");
            assert!(parse_time(text).is_none(), "{text}");
        }
        for text in [
            "2024-01-01T00:00:00Z[UTC]",
            "2024-01-01T00:00:00+01:02:03",
            "invalid",
            "",
        ] {
            let expected = text
                .parse::<jiff::Timestamp>()
                .map_err(|e| format!("invalid root expiry: {e}"));
            assert_eq!(parse_root_expiry(text).map_err(|e| e.0), expected, "{text}");
        }
    }

    #[test]
    fn rfc3339_matches_jiff_across_gregorian_cycle_and_offsets() {
        let compare = |text: &str| {
            let expected = text.parse::<jiff::Timestamp>().ok();
            assert_eq!(parse_time(text), expected, "{text}");
            assert_eq!(
                binding::tuf_canonical_time(text.as_bytes()),
                expected
                    .map(expires_text_reference)
                    .unwrap_or_default()
                    .as_bytes(),
                "{text}"
            );
        };
        for year in 1800..=2200 {
            for day in ["01-01", "02-28", "02-29", "03-01", "12-31"] {
                for time in [
                    "T00:00:00Z",
                    "t00:00:00.000000001z",
                    " 12:34:56.789-08:30",
                    "T23:59:59.123456+05:45",
                    "T23:59:60.9Z",
                ] {
                    let text = format!("{year}-{day}{time}");
                    compare(&text);
                }
            }
        }
        for text in [
            "0000-01-01T00:00:00Z",
            "9999-12-31T23:59:59Z",
            "9999-12-30T22:00:00.999999999Z",
            "9999-12-30T22:00:01Z",
            "1969-12-31T23:59:59.999999999Z",
            "2000-03-01T00:15:00.012300000+01:00",
            "1999-12-31T23:59:59.000001-08:00",
            "2024-01-00T00:00:00Z",
            "2024-13-01T00:00:00Z",
            "2024-04-31T00:00:00Z",
            "2024-01-01T24:00:00Z",
            "2024-01-01T12:60:00Z",
            "2024-01-01T00:00:61Z",
            "2024-01-01T00:00:00+01:60",
            "2024-01-01T00:00:00.Z",
            "2024-01-01T00:00:00.1234567890Z",
            "2024-01-01T00:00:00",
            "2024-01-01T00:00:00Zjunk",
        ] {
            compare(text);
        }
    }

    #[test]
    fn vesper_expires_text_matches_reference() {
        for s in [
            "2030-01-02T03:04:05Z",
            "2030-01-02T03:04:05.123Z",
            "2030-01-02T03:04:05.123456Z",
            "2030-01-02T03:04:05.123456789Z",
            "1969-12-31T23:59:59.500Z",
        ] {
            let ts: jiff::Timestamp = s.parse().unwrap();
            assert_eq!(expires_text(ts), expires_text_reference(ts), "ts={s}");
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_expires_text() {
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        let ts: jiff::Timestamp = "2030-01-02T03:04:05.123456Z".parse().unwrap();
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            std::hint::black_box(expires_text(std::hint::black_box(ts)));
        };
        let rust = || {
            std::hint::black_box(expires_text_reference(std::hint::black_box(ts)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "tuf::expires_text port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    fn check_root_chain_bounds_reference(
        roots: &[Vec<u8>],
        bootstrap: &[u8],
        limits: &Limits,
    ) -> Result<(), TufError> {
        if roots.is_empty() || roots.len() > limits.root_updates || roots[0] != bootstrap {
            return fail("invalid checkpoint root chain");
        }
        for bytes in &roots[1..] {
            if bytes.len() as u64 > limits.metadata_file_bytes {
                return fail("checkpoint root exceeds limit");
            }
        }
        Ok(())
    }

    #[test]
    fn vesper_root_chain_bounds_matches_reference() {
        let limits = Limits {
            root_updates: 3,
            metadata_file_bytes: 16,
            ..Limits::default()
        };
        let boot = b"boot";
        let cases: &[Vec<Vec<u8>>] = &[
            vec![],
            vec![b"other".to_vec()],
            vec![boot.to_vec()],
            vec![boot.to_vec(), b"ok1".to_vec(), b"ok2".to_vec()],
            vec![boot.to_vec(), b"1".to_vec(), b"2".to_vec(), b"3".to_vec()],
            vec![boot.to_vec(), vec![b'x'; 17]],
        ];
        for roots in cases {
            let tail_lens: Vec<u64> = roots.iter().skip(1).map(|r| r.len() as u64).collect();
            let head_matches = roots.first().is_some_and(|h| h.as_slice() == boot);
            let got: Result<(), &str> = match binding::tuf_check_root_chain_bounds(
                roots.len() as u64,
                limits.root_updates as u64,
                head_matches,
                &tail_lens,
                limits.metadata_file_bytes,
            ) {
                0 => Ok(()),
                1 => Err("invalid checkpoint root chain"),
                _ => Err("checkpoint root exceeds limit"),
            };
            let want = check_root_chain_bounds_reference(roots, boot, &limits).map_err(|e| {
                if e.0.contains("exceeds") {
                    "checkpoint root exceeds limit"
                } else {
                    "invalid checkpoint root chain"
                }
            });
            assert_eq!(got, want);
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_root_chain_bounds() {
        const ITERS: usize = 5000;
        const EPOCHS: usize = 15;
        let limits = Limits::default();
        let boot = b"boot";
        let roots = vec![boot.to_vec(), b"r2".to_vec(), b"r3".to_vec()];
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let tail_lens: Vec<u64> = roots.iter().skip(1).map(|r| r.len() as u64).collect();
            let head_matches = roots.first().is_some_and(|h| h.as_slice() == boot);
            let _ = std::hint::black_box(binding::tuf_check_root_chain_bounds(
                roots.len() as u64,
                limits.root_updates as u64,
                head_matches,
                &tail_lens,
                limits.metadata_file_bytes,
            ));
        };
        let rust = || {
            let _ = std::hint::black_box(check_root_chain_bounds_reference(
                std::hint::black_box(&roots),
                boot,
                &limits,
            ));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "tuf::root_chain_bounds port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
