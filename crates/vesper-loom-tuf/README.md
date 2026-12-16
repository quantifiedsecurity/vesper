# TUF target verifier

`vesper-loom-tuf` verifies a target from a local repository or a bounded HTTP/1.1 snapshot. Vesper implements the fetch plan, HTTP framing, RFC 3339 parsing, OLPC canonicalization and role verification. The local verifier still uses `tough` 0.24.0 for repository authorization, and the host supplies TCP, the clock and private file storage.

## Direct verification in Vesper

`network::vesper::verify_direct(&request)` is a blocking, opt-in updater.
It verifies the retained root chain, authenticated version floors, metadata
pins, signatures and expiry in Vesper. Delegation order, path constraints
and terminating roles select one entry for both the consistent snapshot
filename and the final artifact check. The host supplies TCP and system
clock samples. Vesper formats the samples and checks the signed timestamps.
Rust adapts the authenticated custom metadata to the public API.

The fetch planner and checkpoint version queries share a Vesper root
reader. It validates the complete document before returning the version,
consistent snapshot flag and expiry text. Reading these fields alone
does not authenticate the root.

With `vesper-root-time`, public root, timestamp, snapshot and targets readers
and root version queries first parse expiry in Vesper. They support basic and
extended dates with four-digit or signed six-digit years,
hour-only or minute-precision times, optional seconds with up to nine
fractional digits, and compact or colon-separated offsets. Public offsets
accept seconds and round their fractional part to the nearest second,
with ties away from zero and a maximum magnitude of 25:59:59. Signed repository
checks retain the stricter RFC 3339 grammar. The default reader still uses
Jiff. Vesper validates optional bracketed time zones and key-value annotations.
The explicit offset determines the instant. Jiff supplies the public timestamp
type, fallback parsing and the original error messages.

When a target path needs authorization, Vesper returns the signed metadata
checkpoint and path from one verification pass. A rejected path can still
carry a valid prefix. The host retains the independent checkpoint operation
for early refusals and already staged bytes. Final verification samples the
clock again after download and checks the actual artifact.

The verifier checks every listed target name, including unrequested
siblings. Each name needs a reachable role whose delegation chain admits
the path or its hash prefix. More than one role can list the same name.
For downloads, the resolver applies delegation order and terminating
roles to choose the entry and its digest before constructing the URL.

`network::vesper::verify_local(&request)` accepts a borrowed `LocalRequest`.
It uses the same Vesper update plan against a private copy of the local
metadata and target directories. The host snapshots both trees. Vesper
checks JSON syntax, Unicode, numeric range and collection sizes for all
metadata, including unrelated files. It builds the delegation graph, retaining both numeric role
names and version-stripped aliases for cycle checks. It reserves checkpoint
space for prospective roots and the union of role names across snapshots.
The opt-in path bypasses the Tough repository loader. It returns
progress to the caller and does not persist it.

On Unix, `updater::start_update_direct(store, request)` runs this local
verifier on an admitted worker thread. Vesper decodes and verifies the prior
state once, then returns the trusted root and the corresponding starting
checkpoint together. The worker saves it before staging and syncs each
new verified prefix before the next planned read. If the handle is dropped,
the worker retains the lock until it finishes. A failed commit prevents
delivery of the target bytes.
The worker uses Vesper for checkpoint time parsing and requires no Tokio
runtime. The default `start_update` still uses Tough.

Persist the returned checkpoint even when the result is an error. On Unix,
`updater::update_network_direct` uses a locked store and syncs authenticated
root, timestamp and snapshot progress before the next request. A storage
failure stops the update. Authenticated rollbacks identify the timestamp
or pinned snapshot floor, or name the missing or downgraded role. Invalid
signatures do not produce rollback diagnostics. Other verification errors
can be less specific than the default Tough loader. The direct API still
fetches all listed target roles. The offline comparisons check rejection
reasons and authenticated progress together. For staged transport errors
they compare the logical filename and verification details independently
of the temporary directory used by each loader.

## Network snapshots

The existing client and Jiff time parsing remain the defaults. The opt-in `network::vesper::verify_network_target` starts at the retained root or the bootstrap root. It requests the next numbered root until a 404 or the configured rotation limit, then timestamp, snapshot, target roles and the requested artifact. For consistent snapshots the client stages versioned metadata first. The verifier resolves the target through the signed delegation tree, then Vesper uses the selected SHA-256 to prefix the artifact name. The client accepts HTTP URLs without credentials, query strings or fragments. It does not follow redirects. It bounds header size and line count and decodes Content-Length, chunked and close-delimited bodies incrementally.

Treat the HTTP connection as public and unauthenticated. Staging filenames come from untrusted metadata. The private staging directory rejects replacement, and only the same final verifier used for offline snapshots can release bytes. Staging failures return the incoming checkpoint. A network request can fail if a snapshot lists unavailable auxiliary roles because the staging plan fetches all listed roles. The Vesper timestamp parser supports four-digit Gregorian years, UTC or minute-resolution offsets, and up to nine fractional digits. It also accepts a space as the date/time separator.

The optional Unix `updater` API owns a locked checkpoint store and gates each subsequent Tough fetch on successful synced checkpoint persistence. It also keeps running when its caller drops the worker handle; process termination and panic remain outside that guarantee.

## Security boundary

The caller supplies an independently trusted bootstrap root and stable configured repository identity. A successful result contains authenticated owned target bytes, their exact signed length and SHA-256, opaque signed custom metadata, verified metadata versions, a verification time, and a checkpoint. Next verification starts from the checkpoint's latest authenticated root. It never silently falls back to bootstrap when previous state is malformed.

**Use `verify_target_attempt` and persist its checkpoint even on error.** It returns `VerificationAttempt { checkpoint: Option<Checkpoint>, result: Result<VerifiedUpdate, TufError> }`. After Tough finishes or fails, authenticated steps in its private datastore are reverified before promotion: consecutive root continuity, timestamp signatures and snapshot-version pins, then snapshot signatures/source hash pins and all snapshot-role floors. A valid newer timestamp establishes its snapshot-version floor even when the snapshot body fails. Root-only checkpoints have absent timestamp/snapshot floors. No failed result exposes target bytes. Invalid request identity/bootstrap/previous state cannot become a new checkpoint.

Progress is returned **only at call completion**, not durably at each internal TUF step. Cancellation, process termination, crash, extraction failure, or a caller failing to persist the returned checkpoint can still lose advancement. A full updater must durably retain each authenticated TUF step before continuing; this library does not implement that transaction state machine. Do not describe an atomic final checkpoint file as a complete crash-safe TUF updater.

The compatibility `verify_target` function returns only a successful update and **discards error progress**. Newer authenticated metadata followed by a later failure can then be replayed at older still-valid versions using the previous checkpoint. This is a rollback/freeze security limitation beyond crash durability. The regression `failed_target_leaves_older_checkpoint_usable_despite_newer_authenticated_metadata` deliberately demonstrates this legacy behavior. Stateful callers should use the attempt API instead.

Checkpoints are caller-protected trusted state. Their checksum detects accidental corruption; it is not a MAC, signature, provenance certificate, or defense against someone rewriting state and recomputing the checksum. Protect state against deletion, tampering, and rewind; serialize operations and persist returned checkpoints on both success and failure before using any target. The core writes only private temporary snapshots/state. The separate Unix `state::CheckpointStore` holds a cooperating-process lock and atomically persists opaque checkpoints; it does not make internal verifier steps durable. Passing `previous: None` explicitly initializes a fresh verifier with no previous version floors and must not be a recovery fallback for lost state.

Checkpoint schema 2 retains a bootstrap fingerprint/repository identity, authenticated root chain, monotonic timestamp version floor, snapshot version floor from authenticated timestamp pins, snapshot-role floors, and observed host time. Zero timestamp/snapshot floors denote root-only state; role floors can remain from an earlier snapshot while a newer timestamp pins a snapshot whose body failed. Complete schema-1 checkpoints remain readable. No partial checkpoint represents target acceptance or package identity authentication.

Root key rotation does not reset authenticated timestamp/snapshot/role floors in this API. This deliberately conservative policy can reject a legitimate repository recovery that requires resetting compromised fast-forwarded versions. Every previous snapshot role must remain and cannot decrease in version, including unrequested delegated roles. Root chain retention is bounded; a long-lived registry can require an explicit trusted bootstrap policy migration after exhausting the configured chain limit.

## Usage

```rust,no_run
use std::path::{Path, PathBuf};
use vesper_loom_tuf::{verify_target_attempt, Limits, LocalRequest};

# #[cfg(unix)]
# async fn example() -> Result<(), Box<dyn std::error::Error>> {
use vesper_loom_tuf::state::CheckpointStore;
let limits = Limits::default();
// Explicit one-time initialization uses CheckpointStore::create; open never resets lost state.
let mut store = CheckpointStore::open(Path::new("protected-registry-state"))?;
let previous = store.load_checkpoint(&limits)?;
let attempt = verify_target_attempt(LocalRequest {
    repository_id: "configured-example-registry".into(),
    bootstrap_root: std::fs::read("trusted-bootstrap-root.json")?,
    metadata_dir: PathBuf::from("repository/metadata"),
    targets_dir: PathBuf::from("repository/targets"),
    target_name: "packages/example-1.0.0.tar".into(),
    previous,
    limits: limits.clone(),
}).await;
if let Some(checkpoint) = &attempt.checkpoint {
    store.commit_checkpoint(checkpoint, &limits)?; // Includes failed verification progress.
}
let update = attempt.result?; // Bytes can be used only after successful state persistence.
# let _ = update.bytes;
# Ok(())
# }
```

`Checkpoint::from_json(bytes, limits)` decodes a bounded wire structure; `verify_target` checks checksum, identity, bootstrap binding, root chain, version floors, and time. `root_version()` is an inspection helper and does not certify an unverified decoded checkpoint. `VerifiedUpdate.custom` is signed but application-specific: Loom namespace/package/version policy must validate its meaning separately.

## Optional Unix owned updater

`updater::start_update(store, request)` transfers an exclusively locked `CheckpointStore` into one admitted standard thread with its own current-thread Tokio runtime. `UpdateRequest` contains the local inputs and limits, **not a caller-supplied previous checkpoint**: the worker loads previous state from its owned store under the OS lock. At most two such workers run per process; each runtime's filesystem blocking pool is also capped at two threads. There is no background queue or unbounded worker manager.

Immediately before each Tough filesystem fetch, the gate harvests and reauthenticates any accepted metadata prefix and synchronously commits its checkpoint through the store. Only a successful file-and-directory sync permits the backend open. If harvest advances a valid prefix before a later check fails, that prefix is still committed before the error is latched. A persistence or harvest failure latches for the remainder of the operation: every subsequent fetch is refused, and outer completion fails even though Tough's root loader treats fetch errors as a missing next root. A final harvest/commit also covers success and ordinary errors, including paths with no next fetch. Target bytes are returned only after final persistence succeeds.

The gate and outer verifier share progress. Failed later private-datastore reads cannot reset final progress to an older clone. The sink separately rejects any decrease in the root-chain prefix, identity, timestamp/snapshot/role floors, or observed host time compared with the last actually committed checkpoint; its remembered committed state changes only after successful persistence. An in-memory checkpoint is never treated as a completed commit.

```rust,no_run
# #[cfg(unix)]
# fn owned_example() -> Result<(), Box<dyn std::error::Error>> {
use std::path::PathBuf;
use vesper_loom_tuf::{Limits, state::CheckpointStore, updater::{UpdateRequest, start_update}};

// Explicit one-time initialization uses CheckpointStore::create; open never resets missing state.
let store = CheckpointStore::open("protected-registry-state")?;
let handle = start_update(store, UpdateRequest {
    repository_id: "configured-example-registry".into(),
    bootstrap_root: std::fs::read("trusted-bootstrap-root.json")?,
    metadata_dir: PathBuf::from("repository/metadata"),
    targets_dir: PathBuf::from("repository/targets"),
    target_name: "packages/example-1.0.0.tar".into(),
    limits: Limits::default(),
})?;
let update = handle.wait()?; // Blocks; final checkpoint is already synced before these bytes arrive.
# let _ = update.bytes;
# Ok(())
# }
```

`UpdateHandle::wait(self)` consumes the handle and blocks for completion; `is_finished()` supports polling. Dropping the handle detaches the worker rather than cancelling it. The worker retains its store/OS lock, verification resources, and admission guard until finalization ends. Source directories must remain available under the filesystem assumptions below. A rejected admission or thread start returns `StartError { error, store }`, so a caller can retry with the same still-owned fresh store; dropping the error intentionally drops that ownership. Admission is released on normal exit, rejected start, or unwinding.

This gate covers Tough fetch boundaries and normal finalization, **not every possible process-failure instant after metadata acceptance**. Killing the process, panic, allocation failure, or I/O failure before a checkpoint can be recovered/committed may still lose advancement. A write failure poisons further commits for that operation and returns no bytes; investigate the stored state and persistence failure rather than silently restarting fresh. Invalid input before any trusted checkpoint exists can leave an explicitly created store incomplete; reopening must fail and recovery must be explicit. The worker is protected against handle-drop cancellation, not process termination, and bounded input sizes do not guarantee wall-clock deadlines for a stalled filesystem. Initial snapshot preparation reads bounded local input files independently of metadata before gated Tough fetches begin.

Existing conservative root-recovery/version-floor rules still apply. No full TUF recovery/reset protocol, package/namespace identity, source correspondence, or provenance guarantee is added by the owned updater.

## Verification and bounds

The implementation snapshots both directories into a private temporary directory before handing them to `tough::FilesystemTransport`. Safe expiry enforcement is unconditional. Tough verifies root threshold continuity, top-level and delegated signatures, snapshot version/hash pins, target authorization through delegation paths/termination, and the target SHA-256. Only a completely consumed successful target stream is returned. Independent exact-length checks cover the timestamp's snapshot pin, snapshot pins for top-level and every loaded delegated targets role, and the target itself. Declaring a larger length with the correct actual hash cannot bypass these checks. Metadata lengths use original immutable source bytes, not Tough's reserialized datastore bytes; both consistent and non-consistent filenames are supported. A failed snapshot length check retains the authenticated timestamp and snapshot-version pin; later top-level/delegated length failures retain the authenticated snapshot-role floors too. Post-read checks sample real host time again, reject detected clock regression, and check root, timestamp, snapshot, top-level targets, and every loaded delegated expiry. No expiration-disable or injected-clock option exists. Before Tough runs, the core reserves worst-case checkpoint wire space for every prospective root and role floor in the bounded immutable snapshot, so a normal accepted step cannot exceed the configured return budget.

Defaults:

| Ceiling | Default |
| --- | ---: |
| Metadata file / total snapshot | 4 MiB / 32 MiB |
| Target file / total target snapshot | 64 MiB / 256 MiB |
| Combined directory entries, including empty directories | 4096 |
| Directory/delegation depth | 32 |
| JSON container depth | 32 |
| Delegation roles / snapshot role entries | 256 |
| Retained root chain / per-load root updates | 64 |
| Serialized checkpoint | 16 MiB |

The entire target directory is copied, so unrelated large files can reject an otherwise valid target. Metadata must be a flat directory containing only bounded JSON metadata files. Target trees can contain nested directories. Extra malformed metadata also rejects the snapshot. Preflight bounds collections and the delegation graph before recursive verification; cycles and excessive graph work are rejected conservatively. These stricter local policies are intentional and can reject repositories accepted by unrestricted TUF clients.

The `files` limit also caps every JSON collection, including signed `targets`, `meta`, and `keys`, per metadata document; each document's JSON traversal also has a `files × roles` node budget. Bootstrap and retained roots receive these checks too. Snapshot role floors and loaded target-role counts have the separate `roles` ceiling. Signed length fields cannot bypass snapshot size limits. Root version overflow is rejected before entering Tough. All root-chain members are reverified with Tough's old/new threshold methods when a checkpoint is used; a newly self-signed root without trusted continuity cannot become an anchor.

## Filesystem and platform assumptions

Tested on Linux. Unix opens regular input files with `O_NOFOLLOW | O_NONBLOCK`; symlinks, special files, and symlink directory ancestors are rejected. The one exception is an ancestor link that only root could create or replace (the link and its parent directory are root-owned and the parent is not group- or world-writable), such as macOS's `/var -> private/var`; the source directory itself and everything inside it must still be real directories and files. Windows code uses `FILE_FLAG_OPEN_REPARSE_POINT` and rejects reparse attributes, but Windows runtime behavior has not been tested in this milestone. Build dependencies include native AWS-LC C code, even with Tough's HTTP feature disabled. No macOS or Windows runtime verification is claimed.

Tough's file transport preserves URL escapes in filesystem paths. Private staging therefore requires an ASCII temporary-directory ancestry without spaces or percent characters. The core checks URL/path round-trip equivalence and rejects an unsupported temporary path with an explicit diagnostic before Tough starts. Configure `TMPDIR` (or the platform temporary directory setting) accordingly. Original source directory paths with spaces/non-ASCII/percent characters are supported through snapshotting; encoded or unusual target/role filenames remain subject to Tough's file-repository conventions.

The caller must prevent concurrent replacement of source directory ancestors during snapshot construction. The implementation checks ancestors, rejects symlinks/reparse points, and opens leaf files without following them, but does not implement directory-handle-relative traversal resistant to an adversary replacing parent directories between checks. Once constructed, Tough reads only the private immutable snapshot, so later input mutations cannot alter accepted target bytes. Mixed source-file versions fail signed hash/version checks; unauthenticated source filenames never become trust anchors.

Requested target names support **ASCII letters/digits plus `._~+@-`, with `/` as the directory separator**. They must have no empty, `.` or `..` components or Windows device names; each component is limited to 255 bytes. Unicode target names, interior spaces, percent escapes, and other URL-escaped leaf characters are rejected explicitly before verification. Tough's file transport preserves their escapes and cannot reliably open ordinary Unicode/space-named target files, so the core does not claim that support. Original source directory arguments may contain Unicode/spaces/percent characters because snapshotting moves them under the supported private staging path; relative arguments are allowed but parent traversal is rejected. Copied repository entries follow a broader platform-safe UTF-8 component policy, allowing encoded metadata role filenames and unrequested files. Snapshotting can perform bounded blocking filesystem work within the async call; applications needing an interactive executor should isolate the operation on their own worker runtime.

The OS wall clock and its integrity remain trust assumptions. Tough's accepted metadata encodings and canonicalization rules also apply; fixtures use whole-second RFC3339 expiries for portable signature round trips. A detected backward clock fails verification, but a falsified host clock is not a trusted time service.

## Unix checkpoint store

Enable `vesper-checkpoint-store` to read and publish checkpoints through
`@vesper-std/fs`. Reads borrow the checked file descriptor and consume at
most one byte beyond the checkpoint limit. During recovery, Vesper recognizes
staging names with decimal process and counter fields. The host checks each
entry before removing it. Vesper writes the private staging file, syncs its contents,
renames it over the previous checkpoint and syncs the directory. The Unix
host retains the exclusive lock, checks ownership and permissions, opens
the private file and removes any staging file left by an error. A failure
after rename can leave the new checkpoint visible. Reopen the store before
continuing after any publication failure. Rust remains the default.

`state::CheckpointStore` provides explicit `create` and `open`, bounded
`load_checkpoint`, and `commit_checkpoint`. Keep its exclusive OS-lock guard
through loading, verification and committing. State directories must belong to
the current user with mode 0700 (or stricter); state/lock files must have no
group/other permissions. Parent directories must be protected against concurrent
replacement, and the persistent lock file must never be deleted. Missing state
in an existing directory, corrupt JSON, symlinks and unsafe permissions fail;
they never trigger implicit bootstrap initialization.

Commits write a private same-directory temporary file, sync it, rename over the
checkpoint, then sync the directory. A storage-write failure poisons the guard:
reopen to inspect recovered state before another attempt. Serialization/size
preflight failures do not start a write. The byte limit bounds checkpoint wire
size, rather than transient serialization memory. Reopening under the lock
removes reserved regular staging files left by dead writers; scanning more than
4096 state-directory entries fails for manual recovery. Store paths are fixed
to an absolute path before acquiring the lock, so later working-directory
changes cannot redirect state access. This requires a filesystem
with working file/directory sync and atomic same-directory rename. Tested on
Linux, including live cross-process lock contention, replacement under an
exclusive lock, and child-process exit without Rust cleanup. It does not protect against a state-directory owner
rewriting or deleting files, and does not make in-flight verification steps
durable. In particular, storing only `verify_target` successes does not fix
the failed-verification limitation above. Release target bytes only after all
required checkpoint persistence succeeds.

## Guarantees outside this crate

Successful TUF verification authenticates bytes under the configured repository root. It does not establish OIDC identity, Sigstore/transparency evidence, namespace ownership outside the configured repository, source-tree correspondence, builder independence, hermeticity, ABI compatibility, vulnerabilities, or cache eligibility. Builder attestation quorum verification remains a separate crate and policy.

## Validation

The release suite compares signed delegated fixtures over loopback HTTP with their local verification outcomes, including rejection classes and resuming after root rotation. To compare against the separate Tough repository corpus, set `TUF_FIXTURES` to the unpacked `tough-0.24.0/tests/data` directory and run `cargo test --locked --release -p vesper-loom-tuf --test tuf_port signed_repository_corpus -- --ignored --nocapture`. The corpus must exercise accepted and rejected roots and at least one signed role.

Tests generate real Ed25519-signed TUF repositories with fixed public test seeds. They exercise delegated targets, distinct-key root rotation, loading checkpoint root 2 after old root files disappear, successful and failed-attempt version floors across metadata roles, expired metadata, signature and snapshot hash mutations, scope rejection, target corruption/truncation/oversize, exact-length mismatch, state corruption/mismatched identities, resource limits, filesystem links, numeric role graph cycles/depth, temporary/target-path constraints, and the legacy failed-update limitation above. Independent raw-Tough checks demonstrate its upper-bound metadata-length behavior, while the core rejects larger declared lengths with valid signatures/hashes at all three metadata edges in both snapshot modes and preserves failure progress. Unix integrations exercise manual and owned-worker error-progress persistence, replay rejection, and successful final checkpoint equality. Worker tests inspect actual synced checkpoints before backend opens, force commit/harvest failures through Tough's root-error swallowing, corrupt/remove private state after gate commits, reject stale final root/time state, reject final persistence after target verification, detach a blocked worker deterministically, and recover store ownership from admission/spawn rejection.
