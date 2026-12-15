//! Bounded live HTTP/1.1 network TUF client.
//!
//! Vesper chooses filenames and byte budgets, builds GET requests, and
//! decodes response fragments. The host owns timed streams and a private
//! directory for the staged path. [`verify_direct`] uses Vesper verification.

use super::{
    MAX_HEADER_BYTES, NetworkRequest, READ_CHUNK_BYTES, StagedRepository, connect,
    validate_base_url, verify_staged,
};
use crate::{TufError, VerificationAttempt, binding};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tempfile::TempDir;
use url::Url;
// http.ves decoder results. Any unrecognized value fails closed.
const MORE: u64 = 0;
const COMPLETE: u64 = 1;
const MISSING: u64 = 2;
const LIMIT: u64 = 4;
const BAD_STATUS: u64 = 5;
// fetch.ves staging actions.
const REQUEST_METADATA: u64 = 1;
const REQUEST_TARGET: u64 = 2;
const EXHAUSTED: u64 = 4;
const REQUIRED: u64 = 5;
const RESOLVE_TARGET: u64 = 6;
const GRAPH_DEPTH_OR_CYCLE: u64 = 2;
const GRAPH_LIMIT: u64 = 3;
const GRAPH_FILENAME: u64 = 5;
const GRAPH_JSON: u64 = 6;
const GRAPH_UNSIGNED: u64 = 7;
const GRAPH_MISSING_ROLE: u64 = 8;

/// The verifier supplies the selected role's SHA-256 after authenticating
/// the staged metadata and applying the complete delegation search.
pub(crate) struct ConsistentTarget {
    base: Url,
    max_bytes: u64,
    connect_timeout: Duration,
    read_timeout: Duration,
}

impl ConsistentTarget {
    pub(crate) fn stage(&self, root: &Path, target: &str, digest: &[u8]) -> Result<(), TufError> {
        let path = binding::tuf_consistent_target(target, digest);
        let name = std::str::from_utf8(&path).map_err(|e| TufError(e.to_string()))?;
        let url = join_url(&self.base, name)?;
        let bytes = http_get_bounded(
            &url,
            self.max_bytes,
            self.connect_timeout,
            self.read_timeout,
        )?
        .ok_or_else(|| TufError(format!("target not found: {name}")))?;
        write_staged_file(root, name, &bytes)
    }
}

/// Stage a snapshot with the Vesper fetch plan and HTTP decoder. The
/// same offline verifier authorizes both the legacy and candidate paths.
pub async fn verify_network_target(request: NetworkRequest) -> VerificationAttempt {
    let staged = stage_network_repository(&request);
    verify_staged(request, staged).await
}

fn start_plan<'a>(
    limits: &crate::Limits,
    previous: &'a Option<crate::Checkpoint>,
    bootstrap: &'a Vec<u8>,
) -> Result<(binding::repr::FetchPlan, &'a Vec<u8>), TufError> {
    crate::validate_limits(limits)?;
    let initial_root = match previous {
        Some(checkpoint) => checkpoint
            .state
            .roots
            .last()
            .ok_or_else(|| TufError("invalid checkpoint root chain".into()))?,
        None => bootstrap,
    };
    let plan = binding::tuf_fetch_start(
        initial_root.len() as u64,
        limits.metadata_file_bytes,
        limits.metadata_total_bytes,
        limits.target_bytes,
        limits.targets_total_bytes,
        limits.files as u64,
        limits.roles as u64,
        limits.root_updates as u64,
    )
    .get()
    .ok_or_else(|| TufError("initial root exceeds metadata limit".into()))?;
    Ok((plan, initial_root))
}

/// Opt-in, blocking network client. The Vesper updater authorizes the
/// artifact in memory. Persist returned progress even on a later failure.
pub fn verify_direct(request: &NetworkRequest) -> VerificationAttempt {
    let mut checkpoint = request.previous.clone();
    let result = direct_update(request, &mut checkpoint, None);
    VerificationAttempt { checkpoint, result }
}

fn clock_text(sample: SystemTime) -> Result<String, TufError> {
    let (before, duration) = match sample.duration_since(UNIX_EPOCH) {
        Ok(delta) => (false, delta),
        Err(error) => (true, error.duration()),
    };
    let text = binding::tuf_clock_time(before, duration.as_secs(), duration.subsec_nanos().into());
    if text.is_empty() {
        return crate::fail("system clock outside supported timestamp range");
    }
    String::from_utf8(text).map_err(|e| TufError(e.to_string()))
}

pub(crate) fn direct_update(
    request: &NetworkRequest,
    progress: &mut Option<crate::Checkpoint>,
    sink: Option<&dyn crate::ProgressSink>,
) -> Result<crate::VerifiedUpdate, TufError> {
    validate_base_url(&request.metadata_base_url)?;
    validate_base_url(&request.targets_base_url)?;
    validate_relative_path(&request.target_name)?;
    run_update(
        Update {
            repository_id: &request.repository_id,
            target: &request.target_name,
            bootstrap: &request.bootstrap_root,
            previous_checkpoint: &request.previous,
            limits: &request.limits,
        },
        progress,
        sink,
        None,
        |source, path, limit| {
            let base = match source {
                Source::Metadata => &request.metadata_base_url,
                Source::Target => &request.targets_base_url,
            };
            http_get_bounded(
                &join_url(base, path)?,
                limit,
                request.connect_timeout,
                request.read_timeout,
            )
        },
    )
}

enum Source {
    Metadata,
    Target,
}

struct LocalStage<'a> {
    request: &'a crate::LocalRequest,
    directory: TempDir,
}

impl LocalStage<'_> {
    fn stage(&self, checkpoint: &crate::Checkpoint, wire: &[u8]) -> Result<(), TufError> {
        let metadata = self.directory.path().join(crate::STAGING_METADATA_DIR);
        let targets = self.directory.path().join(crate::STAGING_TARGETS_DIR);
        let limits = &self.request.limits;
        let mut files = 0;
        crate::snapshot_tree(
            &self.request.metadata_dir,
            &metadata,
            limits,
            true,
            &mut files,
        )?;
        crate::snapshot_tree(
            &self.request.targets_dir,
            &targets,
            limits,
            false,
            &mut files,
        )?;
        let mut graph = binding::tuf_local_graph();
        let mut reservation = binding::tuf_reservation_start(
            wire,
            checkpoint.root_version()?,
            limits.root_updates as u64,
            limits.roles as u64,
        );
        if reservation.as_ref().roots() == 0 {
            return crate::fail("invalid checkpoint root chain");
        }
        // Check the complete graph before reporting checkpoint capacity, as
        // the offline loader does. Stop growing the reservation on failure.
        let mut reserved = true;
        for entry in fs::read_dir(metadata)? {
            let entry = entry?;
            let name = entry.file_name();
            let path = entry.path();
            if path
                .extension()
                .is_none_or(|ext| ext != crate::METADATA_EXTENSION)
            {
                return crate::fail("metadata contains a non-JSON file");
            }
            let bytes = fs::read(&path)?;
            crate::bound_json_bytes(&bytes, limits, "invalid metadata JSON")?;
            let stem = path.file_stem().unwrap_or_default();
            match binding::tuf_local_edges(
                &mut graph,
                stem.as_encoded_bytes(),
                &bytes,
                limits.roles as u64,
            ) {
                crate::GRAPH_OK => {}
                GRAPH_LIMIT => return crate::fail("delegation count exceeds limit"),
                GRAPH_FILENAME => return crate::fail("invalid encoded metadata filename"),
                GRAPH_JSON => {
                    return crate::fail("invalid metadata JSON: invalid scalar or nesting");
                }
                GRAPH_UNSIGNED => return crate::fail("metadata missing signed object"),
                _ => return crate::fail("invalid delegated role name"),
            }
            reserved = reserved
                && binding::tuf_reservation_add(&mut reservation, name.as_encoded_bytes(), &bytes)
                && reservation.as_ref().roots() <= limits.root_updates as u64;
        }
        match binding::tuf_local_depth(
            &mut graph,
            limits.directory_depth as u64,
            limits.roles as u64,
        ) {
            crate::GRAPH_OK => {}
            crate::GRAPH_BUDGET => return crate::fail("delegation graph work limit exceeded"),
            _ => return crate::fail("delegation graph depth or cycle exceeds policy"),
        }
        if !reserved {
            return crate::fail("prospective checkpoint collection limit exceeded");
        }
        if reservation.as_ref().wire_bytes() > limits.checkpoint_bytes as u64 {
            return crate::fail("result checkpoint exceeds limit");
        }
        Ok(())
    }

    fn read(&self, source: Source, name: &str, limit: u64) -> Result<Option<Vec<u8>>, TufError> {
        validate_relative_path(name)?;
        let directory = match source {
            Source::Metadata => crate::STAGING_METADATA_DIR,
            Source::Target => crate::STAGING_TARGETS_DIR,
        };
        let path = self.directory.path().join(directory).join(name);
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return crate::fail("TUF staging exceeds limits");
        }
        Ok(Some(bytes))
    }
}

/// Opt-in blocking verification against a private snapshot of both local trees.
/// Retain the authenticated prefix even when later metadata or artifact reads fail.
pub fn verify_local(request: &crate::LocalRequest) -> VerificationAttempt {
    verify_local_with_sink(request, None)
}

pub(crate) fn verify_local_with_sink(
    request: &crate::LocalRequest,
    sink: Option<&dyn crate::ProgressSink>,
) -> VerificationAttempt {
    // Only report progress after the supplied checkpoint has been authenticated.
    let mut checkpoint = None;
    let result = (|| {
        if !crate::valid_name(&request.target_name) {
            return crate::fail(
                "target name must be a supported ASCII relative path (letters, digits, /._~+@-)",
            );
        }
        if request.bootstrap_root.len() as u64 > request.limits.metadata_file_bytes {
            return crate::fail("bootstrap root exceeds limit");
        }
        let stage = LocalStage {
            request,
            directory: tempfile::tempdir()?,
        };
        run_update(
            Update {
                repository_id: &request.repository_id,
                target: &request.target_name,
                bootstrap: &request.bootstrap_root,
                previous_checkpoint: &request.previous,
                limits: &request.limits,
            },
            &mut checkpoint,
            sink,
            Some(&stage),
            |source, path, limit| {
                #[cfg(test)]
                if let Some(store) = sink {
                    let file = stage.directory.path().join(path);
                    store.observe_fetch(&url::Url::from_file_path(file).unwrap());
                }
                stage.read(source, path, limit)
            },
        )
    })();
    VerificationAttempt { checkpoint, result }
}

struct Update<'a> {
    repository_id: &'a str,
    target: &'a String,
    bootstrap: &'a Vec<u8>,
    previous_checkpoint: &'a Option<crate::Checkpoint>,
    limits: &'a crate::Limits,
}

fn run_update(
    Update {
        repository_id,
        target,
        bootstrap,
        previous_checkpoint,
        limits,
    }: Update<'_>,
    progress: &mut Option<crate::Checkpoint>,
    sink: Option<&dyn crate::ProgressSink>,
    local: Option<&LocalStage<'_>>,
    read: impl Fn(Source, &str, u64) -> Result<Option<Vec<u8>>, TufError>,
) -> Result<crate::VerifiedUpdate, TufError> {
    let get = |source, path: &[u8], limit| {
        let name = std::str::from_utf8(path).map_err(|e| TufError(e.to_string()))?;
        read(source, name, limit)
    };
    let started = SystemTime::now();
    let (mut plan, _) = start_plan(limits, previous_checkpoint, bootstrap)?;
    let budget = [
        limits.checkpoint_bytes as u64,
        limits.root_updates as u64,
        limits.roles as u64,
        limits.metadata_file_bytes,
        limits.json_depth as u64,
        limits.files as u64,
        limits.directory_depth as u64,
    ];
    let previous = previous_checkpoint
        .as_ref()
        .map(crate::Checkpoint::to_json)
        .transpose()?
        .unwrap_or_default();
    let mut diagnostic = Vec::new();
    let mut wire = Vec::new();
    let initial = binding::tuf_resume_plan(
        bootstrap,
        &clock_text(started)?,
        repository_id,
        &previous,
        &budget,
        local.is_some(),
        &mut wire,
        &mut diagnostic,
    );
    if initial.is_empty() {
        if !diagnostic.is_empty() {
            return crate::fail(String::from_utf8_lossy(&diagnostic).into_owned());
        }
        return crate::fail("invalid trusted root or checkpoint");
    }
    if let Some(local) = local {
        let initial_state = crate::Checkpoint::from_json(&wire, limits)?;
        if let Some(store) = sink {
            store.commit(&initial_state)?;
        }
        local.stage(progress.insert(initial_state), &wire)?;
    }
    drop(wire);
    let mut pending = Vec::new();
    let mut updates = Vec::new();
    let mut update_ends = Vec::new();
    let mut stamp = Vec::new();
    let mut snapshot = Vec::new();
    let mut names = Vec::new();
    let mut name_ends = Vec::new();
    let mut docs = Vec::new();
    let mut doc_ends = Vec::new();
    let mut document = Some(initial);
    let mut last_sample = started;
    let staged_bytes = loop {
        let mut checkpoint_due = false;
        let mut path = Vec::new();
        let action = binding::tuf_stage_next(
            &mut plan,
            &budget,
            target,
            document.as_deref().unwrap_or_default(),
            document.is_none(),
            &mut checkpoint_due,
            &mut pending,
            &mut path,
            &mut updates,
            &mut update_ends,
            &mut stamp,
            &mut snapshot,
            &mut names,
            &mut name_ends,
            &mut docs,
            &mut doc_ends,
        );
        // The Vesper planner appends a root or fills one of the two signed
        // top-level documents. Sync its authenticated prefix before any GET.
        if (sink.is_some() || local.is_some()) && checkpoint_due {
            let now = SystemTime::now();
            if now < last_sample {
                return crate::fail("system clock moved backward during verification");
            }
            last_sample = now;
            let mut wire = Vec::new();
            let mut diagnostic = Vec::new();
            let accepted = binding::tuf_stage_diagnose(
                bootstrap,
                &stamp,
                &snapshot,
                &clock_text(now)?,
                repository_id,
                &previous,
                &budget,
                &updates,
                &update_ends,
                &mut wire,
                &mut diagnostic,
            );
            if !wire.is_empty() {
                let state = crate::Checkpoint::from_json(&wire, limits)?;
                if let Some(store) = sink {
                    store.commit(&state)?;
                }
                if local.is_some() {
                    *progress = Some(state);
                }
            }
            if !accepted {
                if !diagnostic.is_empty() {
                    return crate::fail(String::from_utf8_lossy(&diagnostic).into_owned());
                }
                return crate::fail("TUF metadata verification failed");
            }
        }
        match action {
            REQUEST_METADATA => document = get(Source::Metadata, &path, plan.max_bytes)?,
            REQUEST_TARGET => {
                let bytes = get(Source::Target, &path, plan.max_bytes)?
                    .ok_or_else(|| TufError(format!("target not found: {target}")))?;
                break Some(bytes);
            }
            RESOLVE_TARGET => break None,
            EXHAUSTED => return crate::fail("TUF staging exceeds limits"),
            REQUIRED => return crate::fail("missing required TUF metadata or target"),
            _ => return crate::fail("invalid TUF metadata or target name"),
        }
    };
    let checkpoint_at = |clock: &str| {
        let wire = binding::tuf_update_progress(
            bootstrap,
            &stamp,
            &snapshot,
            clock,
            repository_id,
            &previous,
            &budget,
            &updates,
            &update_ends,
        );
        crate::Checkpoint::from_json(&wire, limits)
    };
    let staged = SystemTime::now();
    if staged < last_sample {
        return crate::fail("system clock moved backward during verification");
    }
    let sample = clock_text(staged)?;
    let graph = binding::tuf_preflight_roles(&budget, &names, &name_ends, &docs, &doc_ends);
    if graph != crate::GRAPH_OK {
        // The offline loader preflights the graph before applying downloaded
        // metadata. Only the initial state is returned on preflight failure.
        // A durable sink has already synced each verified prefix independently.
        if sink.is_none() && local.is_none() {
            let wire = binding::tuf_update_progress(
                bootstrap,
                &[],
                &[],
                &sample,
                repository_id,
                &previous,
                &budget,
                &[],
                &[],
            );
            *progress = Some(crate::Checkpoint::from_json(&wire, limits)?);
        }
        return crate::fail(match graph {
            crate::GRAPH_BUDGET => "delegation graph work limit exceeded",
            GRAPH_DEPTH_OR_CYCLE => "delegation graph depth or cycle exceeds policy",
            GRAPH_LIMIT => "delegation count exceeds limit",
            GRAPH_MISSING_ROLE => {
                return crate::fail(format!(
                    "target authorization: Target file not delegated: {target}"
                ));
            }
            _ => "invalid delegation metadata",
        });
    }
    let refusal = |at: &str, data: Option<&[u8]>, fallback: &str| {
        let reason = binding::tuf_target_diagnostic(
            bootstrap,
            &stamp,
            &snapshot,
            at,
            repository_id,
            &previous,
            &budget,
            &updates,
            &update_ends,
            target,
            &names,
            &name_ends,
            &docs,
            &doc_ends,
            data.unwrap_or_default(),
            data.is_some(),
            limits.target_bytes,
        );
        if reason.is_empty() {
            TufError(fallback.to_owned())
        } else {
            TufError(String::from_utf8_lossy(&reason).into_owned())
        }
    };
    let bytes = if let Some(bytes) = staged_bytes {
        *progress = Some(checkpoint_at(&sample)?);
        bytes
    } else {
        let mut prefix = Vec::new();
        let path = binding::tuf_artifact_plan(
            bootstrap,
            &stamp,
            &snapshot,
            &sample,
            repository_id,
            &previous,
            &budget,
            &updates,
            &update_ends,
            target,
            &names,
            &name_ends,
            &docs,
            &doc_ends,
            // Signed length has a per-file bound. The transport additionally
            // enforces the aggregate download budget, as in the staged client.
            limits.target_bytes,
            true,
            &mut prefix,
        );
        // A lookup can fail before reaching signed metadata. Recover the
        // same shorter prefix as the independent checkpoint operation.
        *progress = Some(if prefix.is_empty() {
            checkpoint_at(&sample)?
        } else {
            crate::Checkpoint::from_json(&prefix, limits)?
        });
        drop(prefix);
        if path.is_empty() {
            return Err(refusal(&sample, None, "TUF target authorization failed"));
        }
        let response = get(Source::Target, &path, plan.target_limit);
        if local.is_none() && !matches!(response, Ok(Some(_))) {
            *progress = previous_checkpoint.clone();
        }
        response?.ok_or_else(|| TufError(format!("target not found: {target}")))?
    };
    let now = SystemTime::now();
    if now < staged {
        return crate::fail("system clock moved backward during verification");
    }
    let verified_at = clock_text(now)?;
    let fields = binding::tuf_verified_fields(
        bootstrap,
        &stamp,
        &snapshot,
        &verified_at,
        repository_id,
        &previous,
        &budget,
        &updates,
        &update_ends,
        target,
        &names,
        &name_ends,
        &docs,
        &doc_ends,
        &bytes,
        plan.target_limit,
    );
    let view = fields.as_ref();
    if view.custom().as_slice().is_empty() {
        return Err(refusal(
            &verified_at,
            Some(&bytes),
            "TUF artifact verification failed",
        ));
    }
    // Only the opaque extension crosses into the public Serde value type.
    let custom =
        serde_json::from_slice(view.custom().as_slice()).map_err(|e| TufError(e.to_string()))?;
    let sha256 = String::from_utf8(view.sha256().as_slice().to_vec())
        .map_err(|e| TufError(e.to_string()))?;
    let checkpoint = crate::Checkpoint::from_json(view.checkpoint().as_slice(), limits)?;
    let metadata = crate::MetadataVersions {
        root: checkpoint.root_version()?,
        timestamp: checkpoint.state.timestamp_version,
        snapshot: checkpoint.state.snapshot_version,
        roles: checkpoint.state.role_versions.clone(),
    };
    *progress = Some(checkpoint.clone());
    Ok(crate::VerifiedUpdate {
        length: bytes.len() as u64,
        sha256,
        bytes,
        target_name: target.clone(),
        custom,
        metadata,
        checkpoint,
        verified_at,
    })
}

fn stage_network_repository(request: &NetworkRequest) -> Result<StagedRepository, TufError> {
    validate_base_url(&request.metadata_base_url)?;
    validate_base_url(&request.targets_base_url)?;
    validate_relative_path(&request.target_name)?;

    let dir = TempDir::new().map_err(|e| TufError(format!("create staging dir: {e}")))?;
    let metadata_dir = dir.path().join("metadata");
    let targets_dir = dir.path().join("targets");
    fs::create_dir_all(&metadata_dir).map_err(|e| TufError(format!("create metadata dir: {e}")))?;
    fs::create_dir_all(&targets_dir).map_err(|e| TufError(format!("create targets dir: {e}")))?;

    let limits = &request.limits;
    let (mut plan, initial_root) = start_plan(limits, &request.previous, &request.bootstrap_root)?;
    let mut document = Some(initial_root.clone());
    let mut pending = Vec::new();
    let deferred = loop {
        if let Some(bytes) = &document {
            crate::validate_json_bounds(bytes, limits)?;
        }
        let mut path = Vec::new();
        let action = binding::tuf_fetch_next(
            &mut plan,
            &request.target_name,
            document.as_deref().unwrap_or_default(),
            document.is_none(),
            &mut pending,
            &mut path,
        );
        let (base, root) = match action {
            REQUEST_METADATA => (&request.metadata_base_url, &metadata_dir),
            REQUEST_TARGET => (&request.targets_base_url, &targets_dir),
            RESOLVE_TARGET => {
                break Some(ConsistentTarget {
                    base: request.targets_base_url.clone(),
                    max_bytes: plan.max_bytes,
                    connect_timeout: request.connect_timeout,
                    read_timeout: request.read_timeout,
                });
            }
            EXHAUSTED => return Err(TufError("TUF staging exceeds limits".into())),
            REQUIRED => return Err(TufError("missing required TUF metadata or target".into())),
            _ => return Err(TufError("invalid TUF metadata or target name".into())),
        };
        let name = std::str::from_utf8(&path).map_err(|e| TufError(e.to_string()))?;
        validate_relative_path(name)?;
        let url = join_url(base, name)?;
        document = http_get_bounded(
            &url,
            plan.max_bytes,
            request.connect_timeout,
            request.read_timeout,
        )?;
        if let Some(bytes) = &document {
            write_staged_file(root, name, bytes)?;
        }
        if action == REQUEST_TARGET {
            if document.is_none() {
                return Err(TufError(format!("target not found: {name}")));
            }
            break None;
        }
    };

    Ok(StagedRepository {
        _dir: dir,
        metadata_dir,
        targets_dir,
        deferred,
    })
}

fn write_staged_file(root: &Path, relative: &str, bytes: &[u8]) -> Result<(), TufError> {
    let dest = root.join(relative);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| TufError(format!("create parent dir: {e}")))?;
    }
    // Snapshot role names are untrusted. Refuse to replace even a file
    // already fetched by this operation (including on case-folding hosts).
    fs::File::create_new(&dest)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|e| TufError(format!("write staged file: {e}")))
}

fn validate_relative_path(path: &str) -> Result<(), TufError> {
    const RELATIVE_OK: u64 = 0;
    const RELATIVE_SEGMENT: u64 = 2;
    match binding::tuf_relative_path(path) {
        RELATIVE_OK => Ok(()),
        RELATIVE_SEGMENT => crate::fail(format!("invalid path segment in TUF path: {path}")),
        _ => crate::fail(format!("invalid relative TUF path: {path}")),
    }
}

// Keep the configured origin and require the URL adapter to preserve
// the complete serialized path supplied by Vesper.
fn join_url(base: &Url, relative: &str) -> Result<Url, TufError> {
    let path = binding::tuf_http_path(base.path(), relative);
    if path.is_empty() {
        validate_relative_path(relative)?;
        return crate::fail("invalid repository URL");
    }
    let mut url = base.clone();
    url.set_path(std::str::from_utf8(&path).map_err(|e| TufError(e.to_string()))?);
    if url.path().as_bytes() != path {
        return crate::fail("invalid repository URL");
    }
    Ok(url)
}

/// Performs a single bounded HTTP/1.1 `GET` request.
///
/// Returns `Ok(Some(body))` on `200 OK`, `Ok(None)` on `404 Not Found`, and
/// `Err` on any other status, malformed response, timeout, or byte-limit
/// violation.
pub fn http_get_bounded(
    url: &Url,
    max_bytes: u64,
    connect_timeout: Duration,
    read_timeout: Duration,
) -> Result<Option<Vec<u8>>, TufError> {
    let (mut stream, host, port) = connect(url, connect_timeout, read_timeout)?;
    let request = binding::tuf_http_get(url.path(), host, u64::from(port));
    if request.is_empty() {
        return Err(TufError("invalid HTTP request target".into()));
    }
    stream
        .write_all(&request)
        .map_err(|e| TufError(format!("write HTTP request: {e}")))?;
    read_response(stream, max_bytes)
}

// Each ABI call borrows the fixed line buffer and emits only this read's
// body bytes. Never pass the growing target across the boundary again.
fn read_response(mut stream: impl Read, max_bytes: u64) -> Result<Option<Vec<u8>>, TufError> {
    let mut decoder = binding::repr::HttpDecoder {
        phase: 0,
        status: 0,
        lines: 0,
        header_bytes: 0,
        line_len: 0,
        received: 0,
        remaining: 0,
        has_length: Default::default(),
        chunked: Default::default(),
    };
    let mut scratch = [0; MAX_HEADER_BYTES];
    let mut buf = [0; READ_CHUNK_BYTES];
    let mut body = Vec::new();
    let mut fragment = Vec::new();
    loop {
        let count = stream
            .read(&mut buf)
            .map_err(|e| TufError(format!("read HTTP response: {e}")))?;
        fragment.clear();
        let result = binding::tuf_http_feed(
            &mut decoder,
            &mut scratch,
            &buf[..count],
            max_bytes,
            &mut fragment,
        );
        match result {
            MORE | COMPLETE => {
                body.extend_from_slice(&fragment);
                if result == COMPLETE {
                    return Ok(Some(body));
                }
            }
            MISSING => return Ok(None),
            LIMIT => return Err(TufError("HTTP response exceeds limit".into())),
            BAD_STATUS => {
                return Err(TufError(format!(
                    "unexpected HTTP status {}",
                    decoder.status
                )));
            }
            _ => return Err(TufError("malformed or truncated HTTP response".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};

    #[test]
    fn local_scalar_preflight_matches_serde_json() {
        let limits = crate::Limits {
            json_depth: 128,
            ..Default::default()
        };
        let check = |raw: &[u8]| {
            let mut graph = binding::tuf_local_graph();
            crate::bound_json_bytes(raw, &limits, "json").unwrap();
            let status = binding::tuf_local_edges(&mut graph, b"a", raw, limits.roles as u64);
            let expected = serde_json::from_slice::<serde_json::Value>(raw).is_ok();
            assert_eq!(
                status == crate::GRAPH_OK,
                expected,
                "{}",
                String::from_utf8_lossy(raw)
            );
        };
        for (power, cutoff) in [
            (289, 17976931348623156224u64),
            (290, 1797693134862315648u64),
            (291, 179769313486231599u64),
            (292, 17976931348623157u64),
            (293, 1797693134862315u64),
            (294, 179769313486231u64),
            (295, 17976931348623u64),
            (296, 1797693134862u64),
            (297, 179769313486u64),
            (298, 17976931348u64),
            (299, 1797693134u64),
            (300, 179769313u64),
            (301, 17976931u64),
            (302, 1797693u64),
            (303, 179769u64),
            (304, 17976u64),
            (305, 1797u64),
            (306, 179u64),
            (307, 17u64),
            (308, 1u64),
        ] {
            for sig in [cutoff - 1, cutoff, cutoff + 1] {
                check(format!(r#"{{"signed":{{}},"other":{sig}e{power}}}"#).as_bytes());
            }
        }
        for scalar in [
            "0e99999999999",
            "-1e99999999999",
            "1e-99999999999",
            "179769313486231570000e288",
            "18446744073709551616.0e289",
            "0.00017976931348623157E+312",
            r#""\ud800""#,
            r#""\udc00""#,
            r#""\ud800\udc00""#,
        ] {
            check(format!(r#"{{"signed":{{}},"other":{scalar}}}"#).as_bytes());
        }
        check(b"{\"signed\":{},\"other\":\"\xff\"}");
        for depth in [126, 127] {
            check(
                format!(
                    r#"{{"signed":{}0{}}}"#,
                    "[".repeat(depth),
                    "]".repeat(depth)
                )
                .as_bytes(),
            );
        }
    }

    #[test]
    fn local_graph_matches_directory_preflight() {
        let limits = crate::Limits::default();
        for (stem, child, accepted) in [
            ("0.a", "a", false),
            ("+0002.a", "a", false),
            ("18446744073709551615.a", "a", false),
            ("18446744073709551616.a", "a", true),
            ("1.a", "1.a", false),
            ("a%2Fb", "a/b", false),
            ("%FF", "a", false),
            ("a", "other", true),
        ] {
            let directory = TempDir::new().unwrap();
            let raw = format!(
                r#"{{"signed":{{"delegations":{{"roles":[{{"name":"ignored","na\u006de":"{child}"}}]}}}}}}"#
            );
            fs::write(directory.path().join(format!("{stem}.json")), &raw).unwrap();
            let baseline = crate::preflight_metadata(directory.path(), &limits);
            assert_eq!(baseline.is_ok(), accepted, "{stem}: {baseline:?}");
            let mut graph = binding::tuf_local_graph();
            let max = limits.roles as u64;
            let status = binding::tuf_local_edges(&mut graph, stem.as_bytes(), raw.as_bytes(), max);
            for _ in 0..2 {
                let ok = status == crate::GRAPH_OK
                    && binding::tuf_local_depth(&mut graph, limits.directory_depth as u64, max)
                        == crate::GRAPH_OK;
                assert_eq!(ok, accepted, "{stem}");
            }
        }
    }

    #[test]
    fn reservation_matches_widest_serialized_checkpoint() {
        let mut checkpoint = crate::Checkpoint {
            checksum: "a".repeat(64),
            state: crate::State {
                schema_version: crate::CHECKPOINT_SCHEMA_VERSION,
                repository_id: "local".into(),
                bootstrap_sha256: "b".repeat(64),
                roots: vec![vec![0, 10, 100]],
                timestamp_version: 9,
                snapshot_version: 10,
                role_versions: [("old.json".into(), 123)].into(),
                verified_at: "2026-12-15T00:00:00Z".into(),
            },
        };
        let wire = checkpoint.to_json().unwrap();
        let mut plan = binding::tuf_reservation_start(&wire, 1, 2, 3);
        let root = br#"{"signed":{"_type":"root"}}"#;
        for name in [
            "1.root.json",
            "18446744073709551616.root.json",
            "+002.root.json",
        ] {
            assert!(binding::tuf_reservation_add(
                &mut plan,
                name.as_bytes(),
                root
            ));
        }
        assert_eq!(plan.as_ref().roots(), 2);
        let doc = br#"{"signed":{"_type":"snapshot","meta":{"ignored":{}}, "meta":{"old.json":{},"new\u002ejson":{},"a\"b\\c":{}}}}"#;
        for file in ["snapshot.json", "4.snapshot.json"] {
            assert!(binding::tuf_reservation_add(
                &mut plan,
                file.as_bytes(),
                doc
            ));
        }
        checkpoint.state.roots.push(root.to_vec());
        checkpoint.state.timestamp_version = u64::MAX;
        checkpoint.state.snapshot_version = u64::MAX;
        checkpoint.state.verified_at = crate::LATEST_VERIFIED_AT.into();
        for name in ["old.json", "new.json", "a\"b\\c"] {
            checkpoint.state.role_versions.insert(name.into(), u64::MAX);
        }
        assert_eq!(
            plan.as_ref().wire_bytes(),
            checkpoint.to_json().unwrap().len() as u64
        );
        let excess = br#"{"signed":{"_type":"snapshot","meta":{"extra":{}}}}"#;
        assert!(!binding::tuf_reservation_add(
            &mut plan,
            b"snapshot.json",
            excess
        ));
    }

    #[test]
    fn direct_clock_matches_checkpoint_wire_format() {
        for seconds in [0, 1, 86_400, 951_782_400, 1_700_000_000] {
            for nanos in [0, 1, 100, 100_000, 100_000_000, 999_999_999] {
                let delta = Duration::new(seconds, nanos);
                for sample in [UNIX_EPOCH + delta, UNIX_EPOCH - delta] {
                    let expected = jiff::Timestamp::try_from(sample).unwrap();
                    assert_eq!(clock_text(sample).unwrap(), expected.to_string());
                }
            }
        }
        assert!(binding::tuf_clock_time(false, 0, 1_000_000_000).is_empty());
        assert!(binding::tuf_clock_time(true, u64::MAX, 0).is_empty());
    }

    fn spawn_single_response_server(response: &'static [u8]) -> (Url, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req_buf = [0u8; 1024];
                let _ = stream.read(&mut req_buf);
                let _ = stream.write_all(response);
            }
        });
        let url = Url::parse(&format!("http://{addr}/targets.json")).expect("url");
        (url, handle)
    }

    #[test]
    fn http_get_bounded_reads_content_length_response() {
        let (url, handle) = spawn_single_response_server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\nhello world",
        );
        let body = http_get_bounded(&url, 64, Duration::from_secs(2), Duration::from_secs(2))
            .expect("get ok")
            .expect("200 body");
        handle.join().expect("server thread");
        assert_eq!(body, b"hello world");
    }

    #[test]
    fn http_get_bounded_reads_chunked_response() {
        let (url, handle) = spawn_single_response_server(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n",
        );
        let body = http_get_bounded(&url, 64, Duration::from_secs(2), Duration::from_secs(2))
            .expect("get ok")
            .expect("200 body");
        handle.join().expect("server thread");
        assert_eq!(body, b"hello world");
    }

    #[test]
    fn http_get_bounded_rejects_oversize_content_length() {
        let (url, handle) =
            spawn_single_response_server(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nshort");
        let err = http_get_bounded(&url, 16, Duration::from_secs(2), Duration::from_secs(2))
            .expect_err("oversize rejected");
        handle.join().expect("server thread");
        assert!(err.to_string().contains("exceeds limit"));
    }

    #[test]
    fn http_decoder_handles_every_read_boundary() {
        struct Fragments<'a> {
            bytes: &'a [u8],
            width: usize,
        }
        impl Read for Fragments<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let len = self.width.min(buf.len());
                self.bytes.read(&mut buf[..len])
            }
        }
        for bytes in [
            &b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nabcde"[..],
            b"HTTP/1.0 200 OK\r\n\r\nabcde",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: CHUNKED\r\n\r\n3;test=first\r\nabc\r\n2\r\nde\r\n0\r\nX-Test: ok\r\n\r\n",
        ] {
            for width in 1..=bytes.len() {
                let read = || Fragments { bytes, width };
                assert_eq!(read_response(read(), 5).unwrap().unwrap(), b"abcde");
                assert!(read_response(read(), 4).is_err());
            }
        }
    }

    #[test]
    fn http_decoder_rejects_truncation_ambiguity_and_overflow() {
        for bytes in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nab"[..],
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 0\r\n\r\n0\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551616\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n10000000000000000\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\naXX0\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n0\r\n",
            b"HTTP/1.1 302 Found\r\nLocation: /other\r\n\r\n",
        ] {
            assert!(read_response(bytes, u64::MAX).is_err(), "{bytes:?}");
        }
        let overlong = "X".repeat(MAX_HEADER_BYTES);
        assert!(read_response(overlong.as_bytes(), 1).is_err());
        assert!(binding::tuf_http_get("/ok\r\nX-Test: injected", "localhost", 80).is_empty());
    }

    #[test]
    fn relative_path_and_http_encoding_match_literal_url_segments() {
        let repository = Url::parse("http://example.test/metadata/").unwrap();
        assert!(join_url(&repository, "roles/.\t./file").is_err());
        for name in [
            "", "/", "/a", "a/", ".", "..", "a/.", "a/../b", "a//b", "a//b\\c", "a\\b",
        ] {
            assert_eq!(
                validate_relative_path(name).unwrap_err().to_string(),
                crate::network::validate_relative_path(name)
                    .unwrap_err()
                    .to_string()
            );
            assert!(binding::tuf_http_path("/", name).is_empty());
        }
        let names = (0..=127u8)
            .filter(|&b| !matches!(b, b'/' | b'\\'))
            .map(|b| format!("roles/a{}z.json", char::from(b)))
            .chain(["roles/é雪🌐", "%2e%2e/%2f", "a:b?q#x"].map(String::from));
        for name in names {
            for prefix in ["/", "/dir", "/dir/", "/dir//", "/already%20encoded"] {
                let base = Url::parse(&format!("http://example.test:8080{prefix}")).unwrap();
                let mut expected = base.clone();
                expected
                    .path_segments_mut()
                    .unwrap()
                    .pop_if_empty()
                    .extend(name.split('/'));
                assert_eq!(join_url(&base, &name).unwrap(), expected, "{name:?}");
            }
        }
    }

    #[test]
    fn metadata_names_are_literal_relative_paths() {
        let base = Url::parse("http://example.test/metadata/").unwrap();
        let joined = join_url(&base, "roles/a:b?x#y%2f.json").unwrap();
        assert_eq!(
            joined.as_str(),
            "http://example.test/metadata/roles/a:b%3Fx%23y%252f.json"
        );
    }

    #[test]
    fn validate_base_url_rejects_non_http_and_credentials() {
        let file_url = Url::parse("file:///tmp/repo").expect("url");
        assert!(validate_base_url(&file_url).is_err());
        let cred_url = Url::parse("http://user:pass@127.0.0.1:8080/meta").expect("url");
        assert!(validate_base_url(&cred_url).is_err());
        assert!(validate_relative_path("../escape.bin").is_err());
    }
}
