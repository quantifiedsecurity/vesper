use aws_lc_rs::{rand::SystemRandom, signature::Ed25519KeyPair};
use olpc_cjson::CanonicalFormatter;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs};
use tempfile::TempDir;
use tough::sign::Sign;
use vesper_loom_tuf::{
    Checkpoint, Limits, LocalRequest, TufError, VerificationAttempt, VerifiedUpdate, verify_target,
    verify_target_attempt,
};

#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod binding;

const PAYLOAD: &[u8] = b"authenticated source archive fixture\n";

// Every local fixture exercises the same request against both engines.
// Separate calls sample different wall clocks. Compare all authenticated
// state except that sample and the checksum that covers it.
fn authenticated_state(checkpoint: &Checkpoint) -> Value {
    let mut wire: Value = serde_json::from_slice(&checkpoint.to_json().unwrap()).unwrap();
    wire["state"].as_object_mut().unwrap().remove("verified_at");
    wire["state"].take()
}

fn compare_updates(
    candidate: &Result<VerifiedUpdate, TufError>,
    reference: &Result<VerifiedUpdate, TufError>,
) {
    match (candidate, reference) {
        (Ok(actual), Ok(expected)) => {
            assert_eq!(actual.bytes, expected.bytes);
            assert_eq!(actual.target_name, expected.target_name);
            assert_eq!(actual.length, expected.length);
            assert_eq!(actual.sha256, expected.sha256);
            assert_eq!(actual.custom, expected.custom);
            assert_eq!(json!(actual.metadata), json!(expected.metadata));
            assert_eq!(
                authenticated_state(&actual.checkpoint),
                authenticated_state(&expected.checkpoint)
            );
        }
        (Err(actual), Err(expected)) => {
            // Tough reports a temporary file URL three times. The direct
            // verifier has no staging URL. Compare the logical path and
            // both digests, or the exact signed size constraint.
            let expected = expected.to_string();
            let reason =
                if let Some((stage, url)) = expected.split_once(": Failed to fetch file://") {
                    let (url, rest) = url
                        .split_once(": Transport 'other' error fetching '")
                        .unwrap();
                    let reason = rest.strip_prefix(&format!("file://{url}': ")).unwrap();
                    if let Some(details) =
                        reason.strip_prefix(&format!("Hash mismatch for file://{url}: "))
                    {
                        let (_, path) = url
                            .rsplit_once("/metadata/")
                            .or_else(|| url.rsplit_once("/targets/"))
                            .unwrap();
                        format!("{stage}: Hash mismatch for {path}: {details}")
                    } else {
                        format!("{stage}: {reason}")
                    }
                } else {
                    expected
                };
            assert_eq!(actual.to_string(), reason);
        }
        _ => panic!(
            "Vesper {:?}, reference {:?}",
            candidate.as_ref().err(),
            reference.as_ref().err()
        ),
    }
}

async fn compare_target(request: LocalRequest) -> Result<VerifiedUpdate, TufError> {
    let candidate = vesper_loom_tuf::network::vesper::verify_local(&request);
    let reference = verify_target(request).await;
    compare_updates(&candidate.result, &reference);
    reference
}

async fn compare_attempt(request: LocalRequest) -> VerificationAttempt {
    let candidate = vesper_loom_tuf::network::vesper::verify_local(&request);
    let reference = verify_target_attempt(request).await;
    compare_attempts(&candidate, &reference);
    reference
}

fn compare_attempts(candidate: &VerificationAttempt, reference: &VerificationAttempt) {
    compare_updates(&candidate.result, &reference.result);
    assert_eq!(
        candidate.checkpoint.as_ref().map(authenticated_state),
        reference.checkpoint.as_ref().map(authenticated_state),
        "progress after Vesper {:?}, reference {:?}",
        candidate.result.as_ref().err(),
        reference.result.as_ref().err()
    );
}

#[derive(Clone)]
struct Versions {
    timestamp: u64,
    snapshot: u64,
    targets: u64,
    delegated: u64,
}
impl Default for Versions {
    fn default() -> Self {
        Self {
            timestamp: 1,
            snapshot: 1,
            targets: 1,
            delegated: 1,
        }
    }
}

#[derive(Default)]
struct Spec {
    payload: Option<&'static [u8]>,
    omit_custom: bool,
    versions: Versions,
    rotated: bool,
    expired: Option<&'static str>,
    length_delta: u64,
    wrong_scope: bool,
    unrelated_out_of_scope: bool,
    hash_scope: bool,
    shadow_role: Option<&'static str>,
    snapshot_lists_root: bool,
    extra_edges: usize,
    snapshot_length_delta: u64,
    targets_length_delta: u64,
    delegated_length_delta: u64,
    target_name: Option<&'static str>,
    consistent: bool,
}

struct Fixture {
    payload: &'static [u8],
    dir: TempDir,
    bootstrap: Vec<u8>,
    target_name: String,
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn key(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}
fn key_id(key: &Ed25519KeyPair) -> String {
    hex::encode(key.tuf_key().key_id().unwrap().as_ref())
}
async fn signed(value: Value, keys: &[&Ed25519KeyPair]) -> Vec<u8> {
    let mut bytes = Vec::new();
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut bytes,
            CanonicalFormatter::new(),
        ))
        .unwrap();
    let mut signatures = Vec::new();
    for key in keys {
        let signature = Sign::sign(*key, &bytes, &SystemRandom::new())
            .await
            .unwrap();
        signatures.push(json!({"keyid":key_id(key),"sig":hex::encode(signature)}));
    }
    serde_json::to_vec(&json!({"signed":value,"signatures":signatures})).unwrap()
}
fn expiry(spec: &Spec, role: &str) -> String {
    let offset = if spec.expired == Some(role) {
        -86400
    } else {
        86400
    };
    jiff::Timestamp::from_second(jiff::Timestamp::now().as_second() + offset)
        .unwrap()
        .to_string()
}
// Fixed whole-second expiry keeps the bootstrap bytes identical across generated snapshots.
fn root_expiry(spec: &Spec) -> &'static str {
    if spec.expired == Some("root") {
        "2000-01-01T00:00:00Z"
    } else {
        "2999-01-01T00:00:00Z"
    }
}
fn root_value(version: u64, key: &Ed25519KeyPair, expires: &str, consistent: bool) -> Value {
    let id = key_id(key);
    let roles: BTreeMap<_, _> = ["root", "timestamp", "snapshot", "targets"]
        .into_iter()
        .map(|role| (role, json!({"keyids":[id],"threshold":1})))
        .collect();
    json!({"_type":"root","spec_version":"1.0.0","version":version,"expires":expires,
        "consistent_snapshot":consistent,"keys":{id:key.tuf_key()},"roles":roles})
}
fn meta(bytes: &[u8], version: u64) -> Value {
    json!({"version":version,"length":bytes.len(),"hashes":{"sha256":digest(bytes)}})
}
fn metadata_pin(bytes: &[u8], version: u64, extra_length: u64) -> Value {
    let mut value = meta(bytes, version);
    value["length"] = json!(bytes.len() as u64 + extra_length);
    value
}

impl Fixture {
    async fn new(spec: Spec) -> Self {
        Self::new_in(spec, tempfile::tempdir().unwrap()).await
    }
    async fn new_in(spec: Spec, dir: TempDir) -> Self {
        let root1 = key(1);
        let root2 = key(2);
        let delegated_key = key(3);
        let bootstrap = signed(
            root_value(1, &root1, root_expiry(&spec), spec.consistent),
            &[&root1],
        )
        .await;
        fs::create_dir(dir.path().join("metadata")).unwrap();
        fs::create_dir_all(dir.path().join("targets/pkg")).unwrap();
        fs::write(dir.path().join("metadata/1.root.json"), &bootstrap).unwrap();
        let active = if spec.rotated {
            let second = signed(
                root_value(2, &root2, "2999-01-01T00:00:00Z", spec.consistent),
                &[&root1, &root2],
            )
            .await;
            fs::write(dir.path().join("metadata/2.root.json"), second).unwrap();
            &root2
        } else {
            &root1
        };
        let payload = spec.payload.unwrap_or(PAYLOAD);
        let mut target = json!({"length":payload.len() as u64 + spec.length_delta,"hashes":{"sha256":digest(payload)}});
        if !spec.omit_custom {
            target["custom"] = json!({"loom":{"package":"@example/pkg","version":"1.0.0"}});
        }
        let target_name = spec.target_name.unwrap_or("pkg/artifact.bin");
        let mut entries = json!({target_name:target});
        if spec.unrelated_out_of_scope {
            entries["other/unrequested.bin"] = target.clone();
        }
        let delegated = signed(json!({"_type":"targets","spec_version":"1.0.0","version":spec.versions.delegated,"expires":expiry(&spec,"delegated"),
            "targets":entries}), &[&delegated_key]).await;
        let id = key_id(&delegated_key);
        let mut roles = vec![
            json!({"name":"packages","keyids":[id],"threshold":1,"terminating":true,
            "paths":[if spec.wrong_scope { "other/*" } else {"pkg/*"}]}),
        ];
        if spec.hash_scope {
            let scoped = if spec.wrong_scope {
                "other/file"
            } else {
                target_name
            };
            roles[0].as_object_mut().unwrap().remove("paths");
            roles[0]["path_hash_prefixes"] = json!([digest(scoped.as_bytes())]);
        }
        for _ in 0..spec.extra_edges {
            roles.push(roles[0].clone());
        }
        let mut entries = json!({"packages.json":metadata_pin(&delegated,spec.versions.delegated,spec.delegated_length_delta)});
        if let Some(role) = spec.shadow_role {
            // This valid but lower-priority role advertises a different artifact.
            let mut shadow = target.clone();
            shadow["hashes"]["sha256"] = json!(digest(&shadow_payload()));
            shadow["custom"] = json!({"loom":{"package":"shadow"}});
            let version = spec.versions.delegated;
            let bytes = signed(
                json!({"_type":"targets","spec_version":"1.0.0","version":version,
                "expires":expiry(&spec,"delegated"),"targets":{target_name:shadow}}),
                &[&delegated_key],
            )
            .await;
            roles.push(json!({"name":role,"keyids":[id],"threshold":1,"terminating":false,"paths":["pkg/*"]}));
            entries[format!("{role}.json")] = meta(&bytes, version);
            fs::write(
                dir.path().join(format!("metadata/{version}.{role}.json")),
                bytes,
            )
            .unwrap();
        }
        let targets = signed(json!({"_type":"targets","spec_version":"1.0.0","version":spec.versions.targets,"expires":expiry(&spec,"targets"),
            "targets":{},"delegations":{"keys":{id.clone():delegated_key.tuf_key()},"roles":roles}}), &[active]).await;
        if spec.snapshot_lists_root {
            entries["root.json"] = meta(&bootstrap, 1);
        }
        entries["targets.json"] =
            metadata_pin(&targets, spec.versions.targets, spec.targets_length_delta);
        let snapshot = signed(json!({"_type":"snapshot","spec_version":"1.0.0","version":spec.versions.snapshot,"expires":expiry(&spec,"snapshot"),
            "meta":entries}), &[active]).await;
        let timestamp = signed(json!({"_type":"timestamp","spec_version":"1.0.0","version":spec.versions.timestamp,"expires":expiry(&spec,"timestamp"),
            "meta":{"snapshot.json":metadata_pin(&snapshot,spec.versions.snapshot,spec.snapshot_length_delta)}}), &[active]).await;
        for (name, version, bytes) in [
            ("targets.json", spec.versions.targets, targets),
            ("packages.json", spec.versions.delegated, delegated),
            ("snapshot.json", spec.versions.snapshot, snapshot),
            ("timestamp.json", spec.versions.timestamp, timestamp),
        ] {
            let name = if spec.consistent && name != "timestamp.json" {
                format!("{version}.{name}")
            } else {
                name.into()
            };
            fs::write(dir.path().join("metadata").join(name), bytes).unwrap();
        }
        let filename = if spec.consistent {
            format!("{}.{target_name}", digest(payload))
        } else {
            target_name.into()
        };
        let target_path = dir.path().join("targets").join(filename);
        fs::create_dir_all(target_path.parent().unwrap()).unwrap();
        fs::write(target_path, payload).unwrap();
        Self {
            payload,
            dir,
            bootstrap,
            target_name: target_name.to_owned(),
        }
    }
    fn request(&self, previous: Option<Checkpoint>) -> LocalRequest {
        LocalRequest {
            repository_id: "example-registry".into(),
            bootstrap_root: self.bootstrap.clone(),
            metadata_dir: self.dir.path().join("metadata"),
            targets_dir: self.dir.path().join("targets"),
            target_name: self.target_name.clone(),
            previous,
            limits: Limits::default(),
        }
    }
}

// Serve only the signed fixture map. No request path is opened on disk.
fn serve_repository(
    fixture: &Fixture,
    consistent: bool,
    local: LocalRequest,
    observe: impl Fn(&str) + Send + 'static,
) -> (vesper_loom_tuf::network::NetworkRequest, impl FnOnce()) {
    use std::{
        io::{BufRead, BufReader, Write},
        net::{TcpListener, TcpStream},
        thread,
        time::Duration,
    };
    use vesper_loom_tuf::network::NetworkRequest;

    let mut files = BTreeMap::new();
    for entry in fs::read_dir(&local.metadata_dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        files.insert(format!("/meta/{name}"), fs::read(entry.path()).unwrap());
    }
    let path = if consistent {
        format!("{}.{}", digest(fixture.payload), fixture.target_name)
    } else {
        fixture.target_name.clone()
    };
    files.insert(
        format!("/data/{path}"),
        fs::read(local.targets_dir.join(path)).unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let timeout = Duration::from_secs(5);
    let server = thread::spawn(move || {
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(timeout)).unwrap();
            let mut reader = BufReader::new(&socket);
            let mut first = String::new();
            if reader.read_line(&mut first).unwrap() == 0 {
                break;
            }
            let path = first
                .strip_prefix("GET ")
                .unwrap()
                .strip_suffix(" HTTP/1.1\r\n")
                .unwrap();
            for line in reader.lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            observe(path);
            if let Some(bytes) = files.get(path) {
                let mut reply =
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", bytes.len())
                        .into_bytes();
                reply.extend_from_slice(bytes);
                socket.write_all(&reply).unwrap();
            } else {
                socket.write_all(b"HTTP/1.1 404 Not Found\r\n\r\n").unwrap();
            }
        }
    });
    let request = NetworkRequest {
        repository_id: local.repository_id,
        bootstrap_root: local.bootstrap_root,
        metadata_base_url: format!("http://{addr}/meta").parse().unwrap(),
        targets_base_url: format!("http://{addr}/data/").parse().unwrap(),
        target_name: local.target_name,
        previous: local.previous,
        limits: local.limits,
        connect_timeout: timeout,
        read_timeout: timeout,
    };
    (request, move || {
        drop(TcpStream::connect_timeout(&addr, timeout).unwrap());
        server.join().unwrap();
    })
}

async fn network_attempt(
    fixture: &Fixture,
    consistent: bool,
    local: LocalRequest,
) -> vesper_loom_tuf::VerificationAttempt {
    let (request, stop) = serve_repository(fixture, consistent, local, |_| {});
    let candidate = vesper_loom_tuf::network::vesper::verify_direct(&request);
    let attempt = vesper_loom_tuf::network::vesper::verify_network_target(request).await;
    stop();
    if let Err(reference) = &attempt.result
        && matches!(
            reference.to_string().as_str(),
            "initial root exceeds metadata limit"
                | "HTTP response exceeds limit"
                | "delegation count exceeds limit"
                | "delegation graph depth or cycle exceeds policy"
        )
    {
        assert_eq!(
            candidate.result.as_ref().unwrap_err().to_string(),
            reference.to_string()
        );
    }
    compare_attempts(&candidate, &attempt);
    attempt
}

#[tokio::test]
async fn snapshot_root_entry_does_not_require_refetching_the_bootstrap() {
    for consistent in [false, true] {
        let fixture = Fixture::new(Spec {
            consistent,
            snapshot_lists_root: true,
            ..Spec::default()
        })
        .await;
        fs::remove_file(fixture.dir.path().join("metadata/1.root.json")).unwrap();
        let update = network_attempt(&fixture, consistent, fixture.request(None))
            .await
            .result
            .unwrap();
        assert_eq!(update.bytes, fixture.payload);
        let local = vesper_loom_tuf::network::vesper::verify_local(&fixture.request(None))
            .result
            .unwrap();
        assert_eq!(local.bytes, update.bytes);
    }
}

#[tokio::test]
async fn optional_custom_data_is_distinct_from_failed_verification() {
    for consistent in [false, true] {
        let fixture = Fixture::new(Spec {
            consistent,
            omit_custom: true,
            ..Spec::default()
        })
        .await;
        let network = network_attempt(&fixture, consistent, fixture.request(None))
            .await
            .result
            .unwrap();
        let local = vesper_loom_tuf::network::vesper::verify_local(&fixture.request(None))
            .result
            .unwrap();
        for update in [network, local] {
            assert!(update.custom.is_empty());
            assert_eq!(update.sha256, digest(fixture.payload));
        }
    }
}

#[tokio::test]
async fn empty_artifact_still_returns_authenticated_metadata() {
    for consistent in [false, true] {
        let fixture = Fixture::new(Spec {
            payload: Some(b""),
            consistent,
            ..Spec::default()
        })
        .await;
        let update = network_attempt(&fixture, consistent, fixture.request(None))
            .await
            .result
            .unwrap();
        assert!(update.bytes.is_empty());
        assert_eq!(update.sha256, digest(b""));
        assert_eq!(update.custom["loom"]["package"], "@example/pkg");
        let local = vesper_loom_tuf::network::vesper::verify_local(&fixture.request(None))
            .result
            .unwrap();
        assert_eq!(local.bytes, update.bytes);
        assert_eq!(local.custom, update.custom);
    }
}

#[tokio::test]
async fn network_plan_bounds_local_root_remote_metadata_and_artifact_independently() {
    let fixture = Fixture::new(Spec {
        rotated: true,
        ..Spec::default()
    })
    .await;
    let metadata = fixture.dir.path().join("metadata");
    let remote: u64 = [
        "2.root.json",
        "timestamp.json",
        "snapshot.json",
        "targets.json",
        "packages.json",
    ]
    .iter()
    .map(|name| fs::metadata(metadata.join(name)).unwrap().len())
    .sum();
    let initial = fixture.bootstrap.len() as u64;
    let rotated = fs::metadata(metadata.join("2.root.json")).unwrap().len();
    assert!(rotated > initial);
    let target = PAYLOAD.len() as u64;
    let limits = Limits {
        metadata_file_bytes: rotated,
        metadata_total_bytes: remote,
        target_bytes: target,
        targets_total_bytes: target,
        ..Limits::default()
    };
    let mut local = fixture.request(None);
    local.limits = limits.clone();
    let exact = network_attempt(&fixture, false, local)
        .await
        .result
        .unwrap();
    assert_eq!(exact.bytes, PAYLOAD);

    let too_large = "HTTP response exceeds limit";
    let root_error = "initial root exceeds metadata limit";
    let mut resumed = fixture.request(Some(exact.checkpoint.clone()));
    resumed.limits.metadata_file_bytes = rotated - 1;
    let denied = network_attempt(&fixture, false, resumed).await;
    assert_eq!(denied.result.unwrap_err().to_string(), root_error);
    assert_eq!(
        denied.checkpoint.unwrap().to_json().unwrap(),
        exact.checkpoint.to_json().unwrap()
    );

    for (short, expected) in [
        (
            Limits {
                metadata_file_bytes: initial - 1,
                ..limits.clone()
            },
            root_error,
        ),
        (
            Limits {
                metadata_file_bytes: initial,
                ..limits.clone()
            },
            too_large,
        ),
        (
            Limits {
                metadata_total_bytes: remote - 1,
                ..limits.clone()
            },
            too_large,
        ),
        (
            Limits {
                target_bytes: target - 1,
                ..limits.clone()
            },
            too_large,
        ),
        (
            Limits {
                targets_total_bytes: target - 1,
                ..limits
            },
            too_large,
        ),
    ] {
        let mut local = fixture.request(None);
        local.limits = short;
        let attempt = network_attempt(&fixture, false, local).await;
        assert_eq!(attempt.result.unwrap_err().to_string(), expected);
        assert!(attempt.checkpoint.is_none());
    }
}

#[tokio::test]
async fn vesper_resolves_signed_roles_in_delegation_order() {
    for hash_scope in [false, true] {
        for wrong_scope in [false, true] {
            let fixture = Fixture::new(Spec {
                consistent: true,
                hash_scope,
                wrong_scope,
                ..Spec::default()
            })
            .await;
            let local = fixture.request(None);
            let expected = compare_target(fixture.request(None)).await;
            assert_eq!(expected.is_ok(), !wrong_scope, "{expected:?}");
            let top = fs::read(local.metadata_dir.join("1.targets.json")).unwrap();
            let child = fs::read(local.metadata_dir.join("1.packages.json")).unwrap();
            let ends = [top.len() as u64, (top.len() + child.len()) as u64];
            let docs = [top, child].concat();
            let names = b"targetspackages";
            let offsets = ["targets".len() as u64, names.len() as u64];
            let resolve = |name: &str, ends: &[u64]| {
                binding::tuf_resolve_target(name, names, &offsets, &docs, ends)
            };
            assert_eq!(
                resolve(&local.target_name, &ends),
                if wrong_scope { 0 } else { 2 }
            );
            assert_eq!(resolve("pkg/missing", &ends), 0);
            assert_eq!(resolve(&local.target_name, &[ends[0], u64::MAX]), 0);
            assert_eq!(resolve(&local.target_name, &ends[..1]), 0);
        }
    }
}

#[tokio::test]
async fn delegated_lookup_requires_the_parent_authorized_key() {
    let fixture = Fixture::new(Spec::default()).await;
    let dir = fixture.request(None).metadata_dir;
    let top = fs::read(dir.join("targets.json")).unwrap();
    let child: Value =
        serde_json::from_slice(&fs::read(dir.join("packages.json")).unwrap()).unwrap();
    for (seed, expected) in [(3, 2), (1, 0), (2, 0)] {
        let bytes = signed(child["signed"].clone(), &[&key(seed)]).await;
        let docs = [top.as_slice(), &bytes].concat();
        let names = b"targetspackages";
        assert_eq!(
            binding::tuf_resolve_target(
                &fixture.target_name,
                names,
                &["targets".len() as u64, names.len() as u64],
                &docs,
                &[top.len() as u64, docs.len() as u64],
            ),
            expected
        );
    }
}

#[tokio::test]
async fn authenticated_lookup_checks_delegated_snapshot_pins() {
    let fixture = Fixture::new(Spec::default()).await;
    let dir = fixture.request(None).metadata_dir;
    let top = fs::read(dir.join("targets.json")).unwrap();
    let child = fs::read(dir.join("packages.json")).unwrap();
    let docs = [top.as_slice(), &child].concat();
    let names = b"targetspackages";
    let snapshot: Value =
        serde_json::from_slice(&fs::read(dir.join("snapshot.json")).unwrap()).unwrap();
    let timestamp: Value =
        serde_json::from_slice(&fs::read(dir.join("timestamp.json")).unwrap()).unwrap();
    for (pin, slot) in [
        (Some(metadata_pin(&child, 1, 0)), 2),
        (Some(json!({"version":1})), 2),
        (Some(metadata_pin(&child, 2, 0)), 0),
        (Some(metadata_pin(&child, 1, 1)), 0),
        (Some(metadata_pin(&vec![0; child.len()], 1, 0)), 0),
        (None, 0),
    ] {
        let mut payload = snapshot["signed"].clone();
        if let Some(value) = pin {
            payload["meta"]["packages.json"] = value;
        } else {
            payload["meta"]
                .as_object_mut()
                .unwrap()
                .remove("packages.json");
        }
        let snap = signed(payload, &[&key(1)]).await;
        let mut ts = timestamp["signed"].clone();
        ts["meta"]["snapshot.json"] = metadata_pin(&snap, 1, 0);
        let stamp = signed(ts, &[&key(1)]).await;
        assert!(binding::tuf_authenticate_top_roles(
            &fixture.bootstrap,
            &stamp,
            &snap,
            &top
        ));
        assert_eq!(
            binding::tuf_authenticated_target(
                &fixture.bootstrap,
                &stamp,
                &snap,
                &jiff::Timestamp::now().to_string(),
                &fixture.request(None).repository_id,
                &[],
                &lookup_limits(&Limits::default()),
                &[],
                &[],
                &fixture.target_name,
                names,
                &["targets".len() as u64, names.len() as u64],
                &docs,
                &[top.len() as u64, docs.len() as u64],
            ),
            slot
        );
        fs::write(dir.join("snapshot.json"), snap).unwrap();
        fs::write(dir.join("timestamp.json"), stamp).unwrap();
        let expected = compare_target(fixture.request(None)).await;
        assert_eq!(expected.is_ok(), slot != 0, "{expected:?}");
    }
}

#[tokio::test]
async fn consistent_target_follows_delegation_order_independently_of_snapshot_order() {
    // Sort the lower-priority role on either side of packages.json.
    for role in ["archive", "zipped"] {
        let fixture = Fixture::new(Spec {
            consistent: true,
            shadow_role: Some(role),
            ..Spec::default()
        })
        .await;
        let expected = compare_target(fixture.request(None)).await.unwrap();
        for order in [["targets", role, "packages"], ["targets", "packages", role]] {
            let mut names = Vec::new();
            let mut docs = Vec::new();
            let mut name_ends = Vec::new();
            let mut doc_ends = Vec::new();
            for name in order {
                names.extend_from_slice(name.as_bytes());
                name_ends.push(names.len() as u64);
                docs.extend(
                    fs::read(fixture.dir.path().join(format!("metadata/1.{name}.json"))).unwrap(),
                );
                doc_ends.push(docs.len() as u64);
            }
            let slot = binding::tuf_authenticated_target(
                &fixture.bootstrap,
                &fs::read(fixture.dir.path().join("metadata/timestamp.json")).unwrap(),
                &fs::read(fixture.dir.path().join("metadata/1.snapshot.json")).unwrap(),
                &jiff::Timestamp::now().to_string(),
                &fixture.request(None).repository_id,
                &[],
                &lookup_limits(&Limits::default()),
                &[],
                &[],
                &fixture.target_name,
                &names,
                &name_ends,
                &docs,
                &doc_ends,
            );
            assert_ne!(slot, 0);
            assert_eq!(order[slot as usize - 1], "packages");
            let accepts = |data: &[u8], limit| {
                binding::tuf_verify_artifact(
                    &fixture.bootstrap,
                    &fs::read(fixture.dir.path().join("metadata/timestamp.json")).unwrap(),
                    &fs::read(fixture.dir.path().join("metadata/1.snapshot.json")).unwrap(),
                    &jiff::Timestamp::now().to_string(),
                    &fixture.request(None).repository_id,
                    &[],
                    &lookup_limits(&Limits::default()),
                    &[],
                    &[],
                    &fixture.target_name,
                    &names,
                    &name_ends,
                    &docs,
                    &doc_ends,
                    data,
                    limit,
                )
            };
            let exact = PAYLOAD.len() as u64;
            let path = |limit| {
                binding::tuf_artifact_path(
                    &fixture.bootstrap,
                    &fs::read(fixture.dir.path().join("metadata/timestamp.json")).unwrap(),
                    &fs::read(fixture.dir.path().join("metadata/1.snapshot.json")).unwrap(),
                    &jiff::Timestamp::now().to_string(),
                    &fixture.request(None).repository_id,
                    &[],
                    &lookup_limits(&Limits::default()),
                    &[],
                    &[],
                    &fixture.target_name,
                    &names,
                    &name_ends,
                    &docs,
                    &doc_ends,
                    limit,
                )
            };
            assert_eq!(
                path(exact),
                format!("{}.{}", expected.sha256, fixture.target_name).as_bytes()
            );
            assert!(path(exact - 1).is_empty());
            let dir = fixture.dir.path().join("metadata");
            let stamp = fs::read(dir.join("timestamp.json")).unwrap();
            let snapshot = fs::read(dir.join("1.snapshot.json")).unwrap();
            let now = jiff::Timestamp::now().to_string();
            let repository = fixture.request(None).repository_id;
            let limits = lookup_limits(&Limits::default());
            let fields = |data: &[u8], roles: &[u8]| {
                binding::tuf_verified_fields(
                    &fixture.bootstrap,
                    &stamp,
                    &snapshot,
                    &now,
                    &repository,
                    &[],
                    &limits,
                    &[],
                    &[],
                    &fixture.target_name,
                    &names,
                    &name_ends,
                    roles,
                    &doc_ends,
                    data,
                    exact,
                )
            };
            let verified = fields(PAYLOAD, &docs);
            let expected_checkpoint = binding::tuf_update_progress(
                &fixture.bootstrap,
                &stamp,
                &snapshot,
                &now,
                &repository,
                &[],
                &limits,
                &[],
                &[],
            );
            assert!(!expected_checkpoint.is_empty());
            assert_eq!(
                verified.as_ref().checkpoint().as_slice(),
                expected_checkpoint
            );
            let mut invalid_top = docs.clone();
            invalid_top[0] = b'!';
            let plan = |roles: &[u8], limit, prefix: &mut Vec<u8>| {
                binding::tuf_artifact_plan(
                    &fixture.bootstrap,
                    &stamp,
                    &snapshot,
                    &now,
                    &repository,
                    &[],
                    &limits,
                    &[],
                    &[],
                    &fixture.target_name,
                    &names,
                    &name_ends,
                    roles,
                    &doc_ends,
                    limit,
                    true,
                    prefix,
                )
            };
            let mut prefix = Vec::new();
            assert_eq!(plan(&docs, exact, &mut prefix), path(exact));
            assert_eq!(prefix, expected_checkpoint);
            assert!(plan(&docs, exact - 1, &mut prefix).is_empty());
            assert_eq!(prefix, expected_checkpoint);
            assert!(plan(&invalid_top, exact, &mut prefix).is_empty());
            assert!(prefix.is_empty());
            for refused in [
                fields(&shadow_payload(), &docs),
                fields(PAYLOAD, &invalid_top),
            ] {
                let view = refused.as_ref();
                assert!(view.custom().as_slice().is_empty());
                assert!(view.sha256().as_slice().is_empty());
                assert!(view.checkpoint().as_slice().is_empty());
            }
            assert!(accepts(PAYLOAD, exact));
            assert!(!accepts(PAYLOAD, exact - 1));
            assert!(!accepts(&shadow_payload(), exact));
            assert!(!accepts(&PAYLOAD[1..], exact));
            assert!(!accepts(&[PAYLOAD, b"x"].concat(), exact + 1));
        }
        let actual = network_attempt(&fixture, true, fixture.request(None))
            .await
            .result
            .unwrap();
        assert_eq!(actual.bytes, expected.bytes);
        assert_eq!(actual.sha256, expected.sha256);
    }
}

#[tokio::test]
async fn artifact_path_follows_the_rotated_root_naming_rule() {
    for consistent in [false, true] {
        let mut fixture = Fixture::new(Spec {
            rotated: true,
            consistent,
            ..Spec::default()
        })
        .await;
        fixture.bootstrap = signed(
            root_value(1, &key(1), "2999-01-01T00:00:00Z", !consistent),
            &[&key(1)],
        )
        .await;
        let request = fixture.request(None);
        let dir = &request.metadata_dir;
        fs::write(dir.join("1.root.json"), &fixture.bootstrap).unwrap();
        let next = fs::read(dir.join("2.root.json")).unwrap();
        let prefix = if consistent { "1." } else { "" };
        let read = |role| fs::read(dir.join(format!("{prefix}{role}.json"))).unwrap();
        let top = read("targets");
        let docs = [top.as_slice(), &read("packages")].concat();
        let names = b"targetspackages";
        let path = |updates: &[u8], ends: &[u64], previous: &[u8]| {
            binding::tuf_artifact_path(
                &fixture.bootstrap,
                &fs::read(dir.join("timestamp.json")).unwrap(),
                &read("snapshot"),
                &jiff::Timestamp::now().to_string(),
                &request.repository_id,
                previous,
                &lookup_limits(&request.limits),
                updates,
                ends,
                &fixture.target_name,
                names,
                &["targets".len() as u64, names.len() as u64],
                &docs,
                &[top.len() as u64, docs.len() as u64],
                request.limits.target_bytes,
            )
        };
        assert!(path(&[], &[], &[]).is_empty());
        let filename = path(&next, &[next.len() as u64], &[]);
        let verified = compare_target(fixture.request(None)).await.unwrap();
        assert_eq!(
            filename,
            path(&[], &[], &verified.checkpoint.to_json().unwrap())
        );
        let file = request
            .targets_dir
            .join(String::from_utf8(filename).unwrap());
        assert_eq!(fs::read(file).unwrap(), verified.bytes);
    }
}

#[tokio::test]
async fn signed_length_limit_precedes_consistent_target_download() {
    let fixture = Fixture::new(Spec {
        consistent: true,
        length_delta: 1,
        ..Spec::default()
    })
    .await;
    let request = || {
        let mut request = fixture.request(None);
        request.limits.target_bytes = PAYLOAD.len() as u64;
        request
    };
    for attempt in [
        compare_attempt(request()).await,
        network_attempt(&fixture, true, request()).await,
    ] {
        assert_eq!(
            attempt.result.unwrap_err().to_string(),
            "signed target length exceeds limit"
        );
    }
}

#[tokio::test]
async fn deferred_consistent_target_keeps_download_limit_and_previous_checkpoint() {
    let fixture = Fixture::new(Spec {
        consistent: true,
        ..Spec::default()
    })
    .await;
    let previous = compare_target(fixture.request(None))
        .await
        .unwrap()
        .checkpoint;
    let mut local = fixture.request(Some(previous.clone()));
    local.limits.targets_total_bytes = PAYLOAD.len() as u64 - 1;
    let attempt = network_attempt(&fixture, true, local).await;
    assert_eq!(
        attempt.result.unwrap_err().to_string(),
        "HTTP response exceeds limit"
    );
    assert_eq!(
        attempt.checkpoint.unwrap().to_json().unwrap(),
        previous.to_json().unwrap()
    );
}

#[tokio::test]
async fn network_and_offline_match_signed_delegation_verdicts() {
    for consistent in [false, true] {
        for spec in [
            Spec::default(),
            Spec {
                rotated: true,
                ..Spec::default()
            },
            Spec {
                expired: Some("timestamp"),
                ..Spec::default()
            },
            Spec {
                wrong_scope: true,
                ..Spec::default()
            },
            Spec {
                snapshot_length_delta: 1,
                ..Spec::default()
            },
            Spec {
                length_delta: 1,
                ..Spec::default()
            },
        ] {
            let fixture = Fixture::new(Spec { consistent, ..spec }).await;
            let local = compare_attempt(fixture.request(None)).await;
            let network = network_attempt(&fixture, consistent, fixture.request(None)).await;
            assert_eq!(local.checkpoint.is_some(), network.checkpoint.is_some());
            match (local.result, network.result) {
                (Ok(expected), Ok(actual)) => {
                    assert_eq!(expected.bytes, actual.bytes);
                    assert_eq!(expected.sha256, actual.sha256);
                    assert_eq!(expected.custom, actual.custom);
                    assert_eq!(
                        expected.checkpoint.root_version().unwrap(),
                        actual.checkpoint.root_version().unwrap()
                    );
                    // Resume directly from the latest trusted root, even
                    // after every older root disappears from the server.
                    if actual.checkpoint.root_version().unwrap() > 1 {
                        fs::remove_file(fixture.dir.path().join("metadata/2.root.json")).unwrap();
                        let resumed = network_attempt(
                            &fixture,
                            consistent,
                            fixture.request(Some(actual.checkpoint)),
                        )
                        .await;
                        assert_eq!(resumed.result.unwrap().bytes, PAYLOAD);
                    }
                }
                (Err(expected), Err(actual)) => {
                    let error_class = |err: vesper_loom_tuf::TufError| {
                        err.to_string().split(':').next().unwrap().to_owned()
                    };
                    assert_eq!(error_class(expected), error_class(actual));
                }
                (expected, actual) => panic!("offline {expected:?}, network {actual:?}"),
            }
        }
    }
}

#[tokio::test]
async fn real_delegated_target_roundtrips_checkpoint_and_owned_bytes() {
    let fixture = Fixture::new(Spec::default()).await;
    let verified = compare_target(fixture.request(None)).await.unwrap();
    assert_eq!(verified.bytes, PAYLOAD);
    assert_eq!(verified.sha256, digest(PAYLOAD));
    assert_eq!(verified.length, PAYLOAD.len() as u64);
    assert_eq!(verified.checkpoint.root_version().unwrap(), 1);
    assert_eq!(verified.custom["loom"]["package"], "@example/pkg");
    compare_progress(&fixture, None, &verified.checkpoint, true);
    let checkpoint =
        Checkpoint::from_json(&verified.checkpoint.to_json().unwrap(), &Limits::default()).unwrap();
    fs::write(
        fixture.dir.path().join("targets/pkg/artifact.bin"),
        b"changed after successful verification",
    )
    .unwrap();
    assert_eq!(verified.bytes, PAYLOAD);
    assert!(
        compare_target(fixture.request(Some(checkpoint)))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn local_vesper_reuses_authenticated_roots_and_checks_both_trees() {
    use vesper_loom_tuf::network::vesper::verify_local;
    let fixture = Fixture::new(Spec {
        rotated: true,
        ..Spec::default()
    })
    .await;
    let reference = compare_target(fixture.request(None)).await.unwrap();
    let update = verify_local(&fixture.request(None)).result.unwrap();
    assert_eq!(update.bytes, reference.bytes);
    assert_eq!(update.metadata.root, reference.metadata.root);
    assert_eq!(update.metadata.timestamp, reference.metadata.timestamp);
    assert_eq!(update.metadata.snapshot, reference.metadata.snapshot);
    assert_eq!(update.metadata.roles, reference.metadata.roles);
    assert_eq!(update.custom, reference.custom);
    let request = fixture.request(Some(update.checkpoint));
    fs::remove_file(request.metadata_dir.join("2.root.json")).unwrap();
    assert_eq!(
        verify_local(&request).result.unwrap().bytes,
        reference.bytes
    );
    let extra = request.metadata_dir.join("unexpected.txt");
    fs::write(&extra, b"{}").unwrap();
    let attempt = verify_local(&request);
    assert_eq!(
        attempt.result.unwrap_err().to_string(),
        "metadata contains a non-JSON file"
    );
    assert_eq!(attempt.checkpoint.unwrap().root_version().unwrap(), 2);
    fs::remove_file(extra).unwrap();
    fs::write(request.targets_dir.join(&request.target_name), b"damaged").unwrap();
    let attempt = verify_local(&request);
    assert!(attempt.result.is_err());
    assert_eq!(attempt.checkpoint.unwrap().root_version().unwrap(), 2);
}

#[tokio::test]
async fn root_rotation_survives_removal_of_previous_root_files() {
    let fixture = Fixture::new(Spec {
        rotated: true,
        ..Spec::default()
    })
    .await;
    let verified = compare_target(fixture.request(None)).await.unwrap();
    assert_eq!(verified.checkpoint.root_version().unwrap(), 2);
    let second = fs::read(fixture.dir.path().join("metadata/2.root.json")).unwrap();
    let end = second.len() as u64;
    let request = fixture.request(None);
    let resolve = |state: &[u8], updates: &[u8], ends: &[u64], limit| {
        let limits = Limits {
            root_updates: limit,
            ..Limits::default()
        };
        resume_with_roots(
            &fixture,
            &request.repository_id,
            state,
            &limits,
            updates,
            ends,
        )
    };
    assert_eq!(resolve(&[], &[], &[], 2), 0);
    assert_eq!(resolve(&[], &second, &[end], 2), 2);
    assert_eq!(resolve(&[], &second, &[end], 1), 0);
    assert_eq!(resolve(&[], &second, &[end + 1], 2), 0);
    assert_eq!(resolve(&[], &second, &[], 2), 0);
    let state = verified.checkpoint.to_json().unwrap();
    assert_eq!(resolve(&state, &second, &[end], 3), 0);
    let third = signed(
        root_value(3, &key(2), "2999-01-01T00:00:00Z", false),
        &[&key(2)],
    )
    .await;
    let chain = [second.as_slice(), &third].concat();
    assert_eq!(resolve(&[], &third, &[third.len() as u64], 3), 0);
    assert_eq!(resolve(&[], &chain, &[end], 3), 0);
    assert_eq!(resolve(&[], &chain, &[end, chain.len() as u64], 3), 2);
    assert_eq!(resolve(&state, &third, &[third.len() as u64], 3), 2);
    assert_eq!(resolve(&state, &third, &[third.len() as u64], 2), 0);
    let invalid = signed(
        root_value(2, &key(2), "2999-01-01T00:00:00Z", false),
        &[&key(2)],
    )
    .await;
    assert_eq!(resolve(&[], &invalid, &[invalid.len() as u64], 2), 0);
    fs::remove_file(fixture.dir.path().join("metadata/1.root.json")).unwrap();
    fs::remove_file(fixture.dir.path().join("metadata/2.root.json")).unwrap();
    let update = compare_target(fixture.request(Some(verified.checkpoint)))
        .await
        .unwrap();
    assert_eq!(update.checkpoint.root_version().unwrap(), 2);
    let old = Fixture::new(Spec::default()).await;
    let error = compare_target(old.request(Some(update.checkpoint)))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("verification"), "{error}");
}

#[tokio::test]
async fn checkpoint_identity_and_bootstrap_match_the_reference() {
    let mut fixture = Fixture::new(Spec::default()).await;
    for (identity, accepted) in [
        (String::new(), false),
        ("registry\u{85}".into(), false),
        ("registry\n".into(), false),
        ("a".repeat(257), false),
        ("é".repeat(128), true),
        (r#"test"registry\name"#.into(), true),
    ] {
        let mut request = fixture.request(None);
        request.repository_id.clone_from(&identity);
        let result = compare_target(request).await;
        assert_eq!(result.is_ok(), accepted, "{identity:?}");
        assert_eq!(resume_target(&fixture, &identity, &[]) != 0, accepted);
        if let Ok(verified) = result {
            let state = verified.checkpoint.to_json().unwrap();
            assert_eq!(resume_target(&fixture, &identity, &state), 2);
        }
    }
    let mut bootstrap: Value = serde_json::from_slice(&fixture.bootstrap).unwrap();
    bootstrap["signatures"] = json!([]);
    fixture.bootstrap = serde_json::to_vec(&bootstrap).unwrap();
    let request = fixture.request(None);
    assert_eq!(resume_target(&fixture, &request.repository_id, &[]), 0);
    assert!(compare_target(request).await.is_err());
}

fn shadow_payload() -> Vec<u8> {
    let mut bytes = PAYLOAD.to_vec();
    bytes[0] ^= 1;
    bytes
}

fn lookup_limits(limits: &Limits) -> [u64; 7] {
    [
        limits.checkpoint_bytes as u64,
        limits.root_updates as u64,
        limits.roles as u64,
        limits.metadata_file_bytes,
        limits.json_depth as u64,
        limits.files as u64,
        limits.directory_depth as u64,
    ]
}

fn resume_target(fixture: &Fixture, repository: &str, state: &[u8]) -> u64 {
    resume_with_limits(fixture, repository, state, &Limits::default())
}

fn resume_with_limits(fixture: &Fixture, repository: &str, state: &[u8], limits: &Limits) -> u64 {
    resume_with_roots(fixture, repository, state, limits, &[], &[])
}

fn resume_with_roots(
    fixture: &Fixture,
    repository: &str,
    state: &[u8],
    limits: &Limits,
    updates: &[u8],
    ends: &[u64],
) -> u64 {
    let dir = fixture.request(None).metadata_dir;
    let top = fs::read(dir.join("targets.json")).unwrap();
    let child = fs::read(dir.join("packages.json")).unwrap();
    let docs = [top.as_slice(), &child].concat();
    let names = b"targetspackages";
    binding::tuf_authenticated_target(
        &fixture.bootstrap,
        &fs::read(dir.join("timestamp.json")).unwrap(),
        &fs::read(dir.join("snapshot.json")).unwrap(),
        &jiff::Timestamp::now().to_string(),
        repository,
        state,
        &lookup_limits(limits),
        updates,
        ends,
        &fixture.target_name,
        names,
        &["targets".len() as u64, names.len() as u64],
        &docs,
        &[top.len() as u64, docs.len() as u64],
    )
}

#[tokio::test]
async fn escaped_role_floors_survive_checkpoint_recovery() {
    let fixture = Fixture::new(Spec::default()).await;
    let request = fixture.request(None);
    let dir = &request.metadata_dir;
    let payload = |name: &str| {
        let value: Value = serde_json::from_slice(&fs::read(dir.join(name)).unwrap()).unwrap();
        value["signed"].clone()
    };
    let role = r#"quoted"role\name.json"#;
    let mut snap = payload("snapshot.json");
    snap["meta"][role] = snap["meta"]["packages.json"].clone();
    let snap = signed(snap, &[&key(1)]).await;
    let mut stamp = payload("timestamp.json");
    stamp["meta"]["snapshot.json"] = meta(&snap, 1);
    let stamp = signed(stamp, &[&key(1)]).await;
    let now = jiff::Timestamp::now().to_string();
    let limits = lookup_limits(&request.limits);
    let progress = |previous: &[u8], snapshot: &[u8]| {
        binding::tuf_update_progress(
            &fixture.bootstrap,
            &stamp,
            snapshot,
            &now,
            &request.repository_id,
            previous,
            &limits,
            &[],
            &[],
        )
    };
    let state = progress(&[], &snap);
    let parsed: Value = serde_json::from_slice(&state).unwrap();
    assert_eq!(parsed["state"]["role_versions"][role], 1);
    assert_eq!(
        binding::tuf_resume_root(
            &fixture.bootstrap,
            &now,
            &request.repository_id,
            &state,
            &limits
        ),
        fixture.bootstrap
    );
    assert_eq!(progress(&state, &snap), state);
    assert_eq!(progress(&state, b"{}"), state);
    for previous in [&[][..], state.as_slice(), b"invalid"] {
        let mut diagnostic = Vec::new();
        let expected_root = binding::tuf_resume_diagnose(
            &fixture.bootstrap,
            &now,
            &request.repository_id,
            previous,
            &limits,
            &mut diagnostic,
        );
        let expected_wire = binding::tuf_update_progress(
            &fixture.bootstrap,
            &[],
            &[],
            &now,
            &request.repository_id,
            previous,
            &limits,
            &[],
            &[],
        );
        for local in [true, false] {
            let mut wire = vec![1];
            let mut actual_error = vec![1];
            let actual = binding::tuf_resume_plan(
                &fixture.bootstrap,
                &now,
                &request.repository_id,
                previous,
                &limits,
                local,
                &mut wire,
                &mut actual_error,
            );
            assert_eq!(actual, expected_root);
            if previous == b"invalid" {
                assert!(actual.is_empty());
            } else {
                assert_eq!(actual, fixture.bootstrap);
            }
            assert_eq!(actual_error, diagnostic);
            if local && !actual.is_empty() {
                assert!(!wire.is_empty());
                assert_eq!(wire, expected_wire);
            } else {
                assert!(wire.is_empty());
            }
        }
    }
}

#[tokio::test]
async fn all_persisted_role_version_floors_reject_valid_signed_rollbacks() {
    let initial = Fixture::new(Spec {
        versions: Versions {
            timestamp: 3,
            snapshot: 3,
            targets: 3,
            delegated: 3,
        },
        ..Spec::default()
    })
    .await;
    let checkpoint = compare_target(initial.request(None))
        .await
        .unwrap()
        .checkpoint;
    let previous = checkpoint.to_json().unwrap();
    let resolve = |fixture: &Fixture, state: &[u8]| {
        resume_target(fixture, &fixture.request(None).repository_id, state)
    };
    assert_eq!(resolve(&initial, &previous), 2);
    assert_eq!(resolve(&initial, b"{"), 0);
    for versions in [
        Versions {
            timestamp: 2,
            snapshot: 3,
            targets: 3,
            delegated: 3,
        },
        Versions {
            timestamp: 4,
            snapshot: 2,
            targets: 3,
            delegated: 3,
        },
        Versions {
            timestamp: 4,
            snapshot: 4,
            targets: 2,
            delegated: 3,
        },
        Versions {
            timestamp: 4,
            snapshot: 4,
            targets: 4,
            delegated: 2,
        },
    ] {
        let fixture = Fixture::new(Spec {
            versions,
            ..Spec::default()
        })
        .await;
        assert_eq!(resolve(&fixture, &[]), 2);
        assert_eq!(resolve(&fixture, &previous), 0);
        let error = compare_target(fixture.request(Some(checkpoint.clone())))
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("rollback"), "{error}");
        let attempt = vesper_loom_tuf::network::vesper::verify_local(
            &fixture.request(Some(checkpoint.clone())),
        );
        let direct = attempt.result.unwrap_err().to_string();
        assert!(error.contains(&direct), "default {error}, direct {direct}");
        assert!(direct.contains("rollback"), "{direct}");
        let role = if error.contains("pinned snapshot") {
            "timestamp.json"
        } else {
            "snapshot.json"
        };
        corrupt_signature(&fixture, role);
        let rejected = vesper_loom_tuf::network::vesper::verify_local(
            &fixture.request(Some(checkpoint.clone())),
        );
        let error = rejected.result.unwrap_err().to_string();
        assert!(!error.contains("rollback"), "{error}");
    }
    let next = Fixture::new(Spec {
        versions: Versions {
            timestamp: 4,
            snapshot: 4,
            targets: 4,
            delegated: 4,
        },
        ..Spec::default()
    })
    .await;
    assert_eq!(resolve(&next, &previous), 2);
    compare_target(next.request(Some(checkpoint)))
        .await
        .unwrap();
}

/// Documents the verifier boundary: no state advancement is returned on failure. A complete TUF
/// updater must retain each newly authenticated role even if a later download fails.
#[tokio::test]
async fn failed_target_leaves_older_checkpoint_usable_despite_newer_authenticated_metadata() {
    let old = Fixture::new(Spec::default()).await;
    let checkpoint = compare_target(old.request(None)).await.unwrap().checkpoint;
    let newer = Fixture::new(Spec {
        rotated: true,
        versions: Versions {
            timestamp: 2,
            snapshot: 2,
            targets: 2,
            delegated: 2,
        },
        ..Spec::default()
    })
    .await;
    // First prove these newer metadata bytes are valid and advance the successful state.
    let advanced = compare_target(newer.request(Some(checkpoint.clone())))
        .await
        .unwrap()
        .checkpoint;
    assert!(compare_target(old.request(Some(advanced))).await.is_err());
    // A target failure discards that advancement in this API. The caller only has its old state.
    fs::write(
        newer.dir.path().join("targets/pkg/artifact.bin"),
        b"corrupt",
    )
    .unwrap();
    assert!(
        compare_target(newer.request(Some(checkpoint.clone())))
            .await
            .is_err()
    );
    compare_target(old.request(Some(checkpoint))).await.unwrap();
}

#[tokio::test]
async fn expiry_freeze_checks_include_every_role_and_root() {
    for role in ["root", "timestamp", "snapshot", "targets", "delegated"] {
        let fixture = Fixture::new(Spec {
            expired: Some(role),
            ..Spec::default()
        })
        .await;
        let error = compare_target(fixture.request(None))
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("expired"), "{role}: {error}");
        let dir = fixture.request(None).metadata_dir;
        let stamp = fs::read(dir.join("timestamp.json")).unwrap();
        let snapshot = fs::read(dir.join("snapshot.json")).unwrap();
        let top = fs::read(dir.join("targets.json")).unwrap();
        let child = fs::read(dir.join("packages.json")).unwrap();
        let expired = match role {
            "root" => &fixture.bootstrap,
            "timestamp" => &stamp,
            "snapshot" => &snapshot,
            "targets" => &top,
            "delegated" => &child,
            _ => unreachable!(),
        };
        let document: Value = serde_json::from_slice(expired).unwrap();
        let deadline = document["signed"]["expires"].as_str().unwrap();
        let instant = deadline.parse::<jiff::Timestamp>().unwrap();
        let before = jiff::Timestamp::from_nanosecond(instant.as_nanosecond() - 1).unwrap();
        let docs = [top.as_slice(), &child].concat();
        let names = b"targetspackages";
        let resolve = |clock: &str| {
            binding::tuf_authenticated_target(
                &fixture.bootstrap,
                &stamp,
                &snapshot,
                clock,
                &fixture.request(None).repository_id,
                &[],
                &lookup_limits(&Limits::default()),
                &[],
                &[],
                &fixture.target_name,
                names,
                &["targets".len() as u64, names.len() as u64],
                &docs,
                &[top.len() as u64, docs.len() as u64],
            )
        };
        assert_eq!(resolve(&before.to_string()), 2, "{role}");
        assert_eq!(resolve(deadline), 0, "{role}");
        assert_eq!(resolve(&jiff::Timestamp::now().to_string()), 0, "{role}");
        assert_eq!(resolve(""), 0, "{role}");
    }
}

#[tokio::test]
async fn wrong_hash_truncation_and_shorter_than_signed_length_return_no_update() {
    for contents in [
        vec![b'x'; PAYLOAD.len()],
        PAYLOAD[..PAYLOAD.len() - 1].to_vec(),
        [PAYLOAD, b"extra"].concat(),
    ] {
        let fixture = Fixture::new(Spec::default()).await;
        fs::write(
            fixture.dir.path().join("targets/pkg/artifact.bin"),
            contents,
        )
        .unwrap();
        assert!(compare_target(fixture.request(None)).await.is_err());
    }
    let fixture = Fixture::new(Spec {
        length_delta: 1,
        ..Spec::default()
    })
    .await;
    let error = compare_target(fixture.request(None))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("differs from signed length"), "{error}");
}

#[tokio::test]
async fn invalid_signature_and_snapshot_hash_are_not_accepted() {
    for filename in [
        "timestamp.json",
        "snapshot.json",
        "targets.json",
        "packages.json",
    ] {
        let fixture = Fixture::new(Spec::default()).await;
        let path = fixture.dir.path().join("metadata").join(filename);
        let mut document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        document["signatures"][0]["sig"] = json!("00".repeat(64));
        fs::write(path, serde_json::to_vec(&document).unwrap()).unwrap();
        assert!(
            compare_target(fixture.request(None)).await.is_err(),
            "{filename}"
        );
    }
}

#[tokio::test]
async fn delegation_scope_cannot_be_bypassed_by_raw_target_enumeration() {
    let fixture = Fixture::new(Spec {
        wrong_scope: true,
        ..Spec::default()
    })
    .await;
    assert!(compare_target(fixture.request(None)).await.is_err());
}

#[tokio::test]
async fn a_valid_target_does_not_hide_an_unreachable_sibling() {
    for hash_scope in [false, true] {
        let fixture = Fixture::new(Spec {
            hash_scope,
            unrelated_out_of_scope: true,
            ..Spec::default()
        })
        .await;
        let err = compare_target(fixture.request(None)).await.unwrap_err();
        assert_eq!(
            err.to_string(),
            "TUF metadata verification: Invalid file permissions"
        );
    }
}

#[tokio::test]
async fn duplicate_name_can_be_authorized_by_a_different_role() {
    let fixture = Fixture::new(Spec {
        consistent: true,
        wrong_scope: true,
        shadow_role: Some("archive"),
        ..Spec::default()
    })
    .await;
    let payload = shadow_payload();
    let request = fixture.request(None);
    let path = request
        .targets_dir
        .join(format!("{}.{}", digest(&payload), request.target_name));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, &payload).unwrap();
    let verified = compare_target(request).await.unwrap();
    assert_eq!(verified.bytes, payload);
}

#[tokio::test]
#[ignore = "release ABBA comparison of signed local repository verification"]
async fn abba_signed_local_update() {
    use std::time::{Duration, Instant};
    const WARMUP: usize = 2;
    const EPOCHS: usize = 30;
    let fixture = Fixture::new(Spec {
        consistent: true,
        shadow_role: Some("archive"),
        ..Spec::default()
    })
    .await;
    compare_target(fixture.request(None)).await.unwrap();
    let mut ratios = Vec::with_capacity(EPOCHS);
    for epoch in 0..WARMUP + EPOCHS {
        let mut reference = Duration::ZERO;
        let mut candidate = Duration::ZERO;
        for vesper in [false, true, true, false] {
            let request = fixture.request(None);
            let start = Instant::now();
            let result = if vesper {
                let update = vesper_loom_tuf::network::vesper::verify_local(&request);
                candidate += start.elapsed();
                update.result
            } else {
                let update = verify_target(request).await;
                reference += start.elapsed();
                update
            };
            assert_eq!(result.unwrap().bytes, PAYLOAD);
        }
        if epoch >= WARMUP {
            ratios.push(candidate.as_secs_f64() / reference.as_secs_f64());
        }
    }
    ratios.sort_by(f64::total_cmp);
    let middle = EPOCHS / 2;
    let median = (ratios[middle - 1] + ratios[middle]) / 2.0;
    println!("signed_local_update epochs={EPOCHS} median={median:.3}x");
}

fn edited_checkpoint(
    checkpoint: &Checkpoint,
    mutate: impl FnOnce(&mut Value),
    update_checksum: bool,
) -> Checkpoint {
    let mut value: Value = serde_json::from_slice(&checkpoint.to_json().unwrap()).unwrap();
    mutate(&mut value);
    if update_checksum {
        let mut bytes = Vec::new();
        value["state"]
            .serialize(&mut serde_json::Serializer::with_formatter(
                &mut bytes,
                CanonicalFormatter::new(),
            ))
            .unwrap();
        value["checksum"] = json!(digest(&bytes));
    }
    Checkpoint::from_json(&serde_json::to_vec(&value).unwrap(), &Limits::default()).unwrap()
}

#[tokio::test]
async fn corrupt_mismatched_or_missing_checkpoint_fields_fail_closed() {
    let fixture = Fixture::new(Spec::default()).await;
    let checkpoint = compare_target(fixture.request(None))
        .await
        .unwrap()
        .checkpoint;
    let resume = |f: &Fixture, state: &Checkpoint| {
        resume_target(f, &f.request(None).repository_id, &state.to_json().unwrap())
    };
    assert_eq!(resume(&fixture, &checkpoint), 2);
    assert_eq!(
        resume_target(
            &fixture,
            "different-registry",
            &checkpoint.to_json().unwrap()
        ),
        0
    );
    for field in ["timestamp_version", "snapshot_version"] {
        let invalid = edited_checkpoint(&checkpoint, |v| v["state"][field] = json!(999), false);
        assert_eq!(resume(&fixture, &invalid), 0);
        assert!(
            compare_target(fixture.request(Some(invalid)))
                .await
                .is_err()
        );
    }
    let mut request = fixture.request(Some(checkpoint.clone()));
    request.repository_id = "different-registry".into();
    assert!(compare_target(request).await.is_err());
    let mut request = fixture.request(Some(checkpoint.clone()));
    request.bootstrap_root.push(b' ');
    assert!(compare_target(request).await.is_err());
    let invalid = edited_checkpoint(&checkpoint, |v| v["state"]["roots"][0] = json!([0]), true);
    assert_eq!(resume(&fixture, &invalid), 0);
    assert!(
        compare_target(fixture.request(Some(invalid)))
            .await
            .is_err()
    );
    let future = edited_checkpoint(
        &checkpoint,
        |v| v["state"]["verified_at"] = json!("2999-01-01T00:00:00Z"),
        true,
    );
    assert_eq!(resume(&fixture, &future), 0);
    assert!(
        compare_target(fixture.request(Some(future)))
            .await
            .unwrap_err()
            .to_string()
            .contains("precedes checkpoint")
    );
    let rotated = Fixture::new(Spec {
        rotated: true,
        ..Spec::default()
    })
    .await;
    let rotated_checkpoint = compare_target(rotated.request(None))
        .await
        .unwrap()
        .checkpoint;
    assert_eq!(resume(&rotated, &rotated_checkpoint), 2);
    let state = rotated_checkpoint.to_json().unwrap();
    let resume_limited = |limits| {
        resume_with_limits(
            &rotated,
            &rotated.request(None).repository_id,
            &state,
            &limits,
        )
    };
    assert_eq!(
        resume_limited(Limits {
            checkpoint_bytes: state.len(),
            root_updates: 2,
            roles: 2,
            ..Limits::default()
        }),
        2
    );
    for limits in [
        Limits {
            checkpoint_bytes: state.len() - 1,
            ..Limits::default()
        },
        Limits {
            root_updates: 1,
            ..Limits::default()
        },
        Limits {
            roles: 1,
            ..Limits::default()
        },
        Limits {
            metadata_file_bytes: 1,
            ..Limits::default()
        },
    ] {
        assert_eq!(resume_limited(limits), 0);
    }
    let invalid = edited_checkpoint(
        &rotated_checkpoint,
        |v| {
            let bytes: Vec<u8> = serde_json::from_value(v["state"]["roots"][1].clone()).unwrap();
            let mut root: Value = serde_json::from_slice(&bytes).unwrap();
            root["signed"]["expires"] = json!("2998-01-01T00:00:00Z");
            v["state"]["roots"][1] = json!(serde_json::to_vec(&root).unwrap());
        },
        true,
    );
    assert_eq!(resume(&rotated, &invalid), 0);
    assert!(
        compare_target(rotated.request(Some(invalid)))
            .await
            .unwrap_err()
            .to_string()
            .contains("threshold")
    );
    assert!(Checkpoint::from_json(b"{}", &Limits::default()).is_err());
    let limits = Limits {
        checkpoint_bytes: 1,
        ..Limits::default()
    };
    assert!(Checkpoint::from_json(&checkpoint.to_json().unwrap(), &limits).is_err());
}

#[tokio::test]
async fn noncanonical_paths_and_resource_exhaustion_are_rejected() {
    let fixture = Fixture::new(Spec::default()).await;
    for name in [
        "../pkg/artifact.bin",
        "/pkg/artifact.bin",
        "pkg//artifact.bin",
        "pkg/./artifact.bin",
        "pkg\\artifact.bin",
        "pkg/%2e%2e/artifact.bin",
        "file:///etc/passwd",
        "pkg/CON",
        "pkg/NUL.txt",
        "pkg/COM1",
        "pkg/LPT¹",
        "pkg/trailing.",
        "pkg/trailing ",
        "",
    ] {
        let mut request = fixture.request(None);
        request.target_name = name.into();
        assert!(compare_target(request).await.is_err(), "{name}");
    }
    for which in 0..7 {
        let mut request = fixture.request(None);
        match which {
            0 => request.limits.metadata_file_bytes = 1,
            1 => request.limits.metadata_total_bytes = 1,
            2 => request.limits.target_bytes = 1,
            3 => request.limits.targets_total_bytes = 1,
            4 => request.limits.files = 1,
            5 => request.limits.roles = 1,
            _ => request.limits.checkpoint_bytes = 1,
        }
        assert!(compare_target(request).await.is_err(), "limit {which}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn symlinks_and_special_files_are_rejected_without_following() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new(Spec::default()).await;
    let target = fixture.dir.path().join("targets/pkg/artifact.bin");
    fs::remove_file(&target).unwrap();
    symlink("/dev/zero", &target).unwrap();
    assert!(compare_target(fixture.request(None)).await.is_err());
    let fixture = Fixture::new(Spec::default()).await;
    let link = fixture.dir.path().join("link");
    symlink(fixture.dir.path().join("metadata"), &link).unwrap();
    let mut request = fixture.request(None);
    request.metadata_dir = link;
    assert!(compare_target(request).await.is_err());
    let fixture = Fixture::new(Spec::default()).await;
    let fifo = fixture.dir.path().join("targets/fifo");
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
    // SAFETY: name is a valid NUL-terminated pathname and mkfifo retains no pointer.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    assert!(compare_target(fixture.request(None)).await.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn symlink_ancestor_in_writable_directory_is_rejected() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let fixture = Fixture::new(Spec::default()).await;
    // A link inside a world-writable directory could be replaced by any local user, so it is
    // never trusted, whoever owns it. This also holds when the tests run as root.
    let shared = fixture.dir.path().join("shared");
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
    let link = shared.join("repo");
    symlink(fixture.dir.path(), &link).unwrap();
    let mut request = fixture.request(None);
    request.metadata_dir = link.join("metadata");
    let error = compare_target(request).await.unwrap_err().to_string();
    assert!(error.contains("symlink directory ancestor"), "{error}");
    let mut request = fixture.request(None);
    request.targets_dir = link.join("targets");
    let error = compare_target(request).await.unwrap_err().to_string();
    assert!(error.contains("symlink directory ancestor"), "{error}");
}

/// Regression: macOS temporary directories live under `/var`, a root-owned link to
/// `/private/var`. Verification must accept repositories below such system links.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn system_symlink_ancestor_is_accepted() {
    // Build the fixture explicitly below `/var` so the test does not depend on `TMPDIR`.
    assert!(
        fs::symlink_metadata("/var")
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let dir = tempfile::tempdir_in("/var/tmp").unwrap();
    let fixture = Fixture::new_in(Spec::default(), dir).await;
    compare_target(fixture.request(None)).await.unwrap();
}

#[tokio::test]
async fn metadata_directory_must_be_flat_bounded_json() {
    for name in ["nested", "not-json.txt"] {
        let fixture = Fixture::new(Spec::default()).await;
        let path = fixture.dir.path().join("metadata").join(name);
        if name == "nested" {
            fs::create_dir(path).unwrap();
        } else {
            fs::write(path, b"unrelated").unwrap();
        }
        assert!(compare_target(fixture.request(None)).await.is_err());
    }
}

#[tokio::test]
async fn authenticated_lookup_counts_delegations_independently_of_documents() {
    // Four signed edges share one child document. The roles limit applies
    // to the complete set of edges, even after an earlier role matches.
    let fixture = Fixture::new(Spec {
        extra_edges: 3,
        ..Spec::default()
    })
    .await;
    let mut request = fixture.request(None);
    request.limits.roles = 4;
    assert_eq!(
        resume_with_limits(&fixture, &request.repository_id, &[], &request.limits),
        2
    );
    request.limits.roles = 3;
    assert_eq!(
        resume_with_limits(&fixture, &request.repository_id, &[], &request.limits),
        0
    );
    let error = network_attempt(&fixture, false, request)
        .await
        .result
        .unwrap_err();
    assert_eq!(error.to_string(), "delegation count exceeds limit");
}

#[tokio::test]
async fn authenticated_lookup_bounds_signed_cycles_and_json_work() {
    let fixture = Fixture::new(Spec::default()).await;
    let request = fixture.request(None);
    let repository = &request.repository_id;
    for limits in [
        Limits {
            json_depth: 1,
            ..Limits::default()
        },
        Limits {
            files: 1,
            ..Limits::default()
        },
    ] {
        assert_eq!(resume_with_limits(&fixture, repository, &[], &limits), 0);
        let mut constrained = fixture.request(None);
        constrained.limits = limits;
        assert!(compare_target(constrained).await.is_err());
    }
    let huge = Limits {
        files: usize::MAX,
        ..Limits::default()
    };
    assert_eq!(resume_with_limits(&fixture, repository, &[], &huge), 2);
    let dir = &request.metadata_dir;
    let payload = |name: &str| {
        let value: Value = serde_json::from_slice(&fs::read(dir.join(name)).unwrap()).unwrap();
        value["signed"].clone()
    };
    let mut child = payload("packages.json");
    // The role already supplies the matching target. Its self-delegation
    // is validly signed and outside the requested scope, but still cyclic.
    let signer = key(3);
    let id = key_id(&signer);
    child["delegations"] = json!({
        "keys": { id.clone(): signer.tuf_key() },
        "roles": [{"name": "packages", "keyids": [id], "threshold": 1,
            "terminating": false, "paths": ["elsewhere/*"]}]
    });
    let child = signed(child, &[&signer]).await;
    let mut snap = payload("snapshot.json");
    snap["meta"]["packages.json"] = meta(&child, 1);
    let snap = signed(snap, &[&key(1)]).await;
    let mut stamp = payload("timestamp.json");
    stamp["meta"]["snapshot.json"] = meta(&snap, 1);
    let stamp = signed(stamp, &[&key(1)]).await;
    fs::write(dir.join("packages.json"), child).unwrap();
    fs::write(dir.join("snapshot.json"), snap).unwrap();
    fs::write(dir.join("timestamp.json"), stamp).unwrap();
    assert_eq!(resume_target(&fixture, repository, &[]), 0);
    let network = network_attempt(&fixture, false, fixture.request(None)).await;
    assert!(network.result.unwrap_err().to_string().contains("cycle"));
    assert!(
        compare_target(request)
            .await
            .unwrap_err()
            .to_string()
            .contains("cycle")
    );
}

#[tokio::test]
async fn delegation_cycles_and_depth_are_bounded_before_signature_work() {
    let fixture = Fixture::new(Spec::default()).await;
    let path = fixture.dir.path().join("metadata/packages.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    document["signed"]["delegations"] = json!({"roles":[{"name":"packages"}]});
    fs::write(path, serde_json::to_vec(&document).unwrap()).unwrap();
    let error = compare_target(fixture.request(None))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("cycle"), "{error}");
    let fixture = Fixture::new(Spec::default()).await;
    fs::create_dir_all(fixture.dir.path().join("targets/a/b/c")).unwrap();
    let mut request = fixture.request(None);
    request.limits.directory_depth = 1;
    assert!(
        compare_target(request)
            .await
            .unwrap_err()
            .to_string()
            .contains("directory depth")
    );
}

#[tokio::test]
async fn numeric_role_names_cannot_disconnect_preflight_depth_or_cycle_edges() {
    for cycle in [false, true] {
        let fixture = Fixture::new(Spec::default()).await;
        let graph = if cycle {
            vec![("targets", "1.a"), ("1.a", "1.a")]
        } else {
            vec![("targets", "1.a"), ("1.a", "2.b"), ("2.b", "3.c")]
        };
        for (name, child) in graph {
            let document = json!({"signed":{"delegations":{"roles":[{"name":child}]}}});
            fs::write(
                fixture
                    .dir
                    .path()
                    .join("metadata")
                    .join(format!("{name}.json")),
                serde_json::to_vec(&document).unwrap(),
            )
            .unwrap();
        }
        let mut request = fixture.request(None);
        request.limits.directory_depth = 1;
        let local = vesper_loom_tuf::network::vesper::verify_local(&request)
            .result
            .unwrap_err()
            .to_string();
        assert!(local.contains("delegation graph depth or cycle"), "{local}");
        let error = compare_target(request).await.unwrap_err().to_string();
        assert!(error.contains("delegation graph depth or cycle"), "{error}");
    }
}

#[tokio::test]
async fn authenticate_top_roles_checks_each_signature_and_pin() {
    let fixture = Fixture::new(Spec::default()).await;
    let dir = fixture.request(None).metadata_dir;
    let snapshot = fs::read(dir.join("snapshot.json")).unwrap();
    let stamp = fs::read(dir.join("timestamp.json")).unwrap();
    let top = fs::read(dir.join("targets.json")).unwrap();
    let check = |ts: &[u8], snap: &[u8]| {
        binding::tuf_authenticate_top_roles(&fixture.bootstrap, ts, snap, &top)
    };
    assert!(check(&stamp, &snapshot));
    corrupt_signature(&fixture, "targets.json");
    let bad_top = fs::read(dir.join("targets.json")).unwrap();
    let mut snap: Value = serde_json::from_slice(&snapshot).unwrap();
    snap["signed"]["meta"]["targets.json"] = metadata_pin(&bad_top, 1, 0);
    let repinned = signed(snap["signed"].clone(), &[&key(1)]).await;
    let mut ts: Value = serde_json::from_slice(&stamp).unwrap();
    ts["signed"]["meta"]["snapshot.json"] = metadata_pin(&repinned, 1, 0);
    let refreshed = signed(ts["signed"].clone(), &[&key(1)]).await;
    assert!(!binding::tuf_authenticate_top_roles(
        &fixture.bootstrap,
        &refreshed,
        &repinned,
        &bad_top
    ));
    assert!(!check(&refreshed, &repinned));
    corrupt_signature(&fixture, "timestamp.json");
    assert!(!check(
        &fs::read(dir.join("timestamp.json")).unwrap(),
        &snapshot
    ));
    corrupt_signature(&fixture, "snapshot.json");
    let invalid = fs::read(dir.join("snapshot.json")).unwrap();
    let original: Value = serde_json::from_slice(&stamp).unwrap();
    for (pin, doc, accepted) in [
        (metadata_pin(&snapshot, 1, 0), &snapshot, true),
        (metadata_pin(&snapshot, 2, 0), &snapshot, false),
        (metadata_pin(&snapshot, 1, 1), &snapshot, false),
        (metadata_pin(&invalid, 1, 0), &snapshot, false),
        (metadata_pin(&invalid, 1, 0), &invalid, false),
    ] {
        let mut payload = original["signed"].clone();
        payload["meta"]["snapshot.json"] = pin;
        let signed_stamp = signed(payload, &[&key(1)]).await;
        assert_eq!(check(&signed_stamp, doc), accepted);
    }
}

fn corrupt_signature(fixture: &Fixture, filename: &str) {
    let path = fixture.dir.path().join("metadata").join(filename);
    let mut document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    document["signatures"][0]["sig"] = json!("00".repeat(64));
    fs::write(path, serde_json::to_vec(&document).unwrap()).unwrap();
}

fn version_two() -> Spec {
    Spec {
        versions: Versions {
            timestamp: 2,
            snapshot: 2,
            targets: 2,
            delegated: 2,
        },
        ..Spec::default()
    }
}

fn compare_progress(
    fixture: &Fixture,
    previous: Option<&Checkpoint>,
    checkpoint: &Checkpoint,
    success: bool,
) {
    let attempt =
        vesper_loom_tuf::network::vesper::verify_local(&fixture.request(previous.cloned()));
    assert_eq!(attempt.result.is_ok(), success);
    let state = |value: &Checkpoint| {
        let mut wire: Value = serde_json::from_slice(&value.to_json().unwrap()).unwrap();
        wire["state"].as_object_mut().unwrap().remove("verified_at");
        wire["state"].take()
    };
    assert_eq!(state(&attempt.checkpoint.unwrap()), state(checkpoint));
    let request = fixture.request(None);
    let dir = request.metadata_dir;
    let expected = checkpoint.to_json().unwrap();
    let wire: Value = serde_json::from_slice(&expected).unwrap();
    let clock = wire["state"]["verified_at"].as_str().unwrap();
    let previous = previous
        .map(|value| value.to_json().unwrap())
        .unwrap_or_default();
    let path = dir.join("2.root.json");
    let (updates, ends) = if path.exists() {
        let bytes = fs::read(path).unwrap();
        let end = bytes.len() as u64;
        (bytes, vec![end])
    } else {
        (Vec::new(), Vec::new())
    };
    let actual = binding::tuf_update_progress(
        &fixture.bootstrap,
        &fs::read(dir.join("timestamp.json")).unwrap(),
        &fs::read(dir.join("snapshot.json")).unwrap(),
        clock,
        &request.repository_id,
        &previous,
        &lookup_limits(&request.limits),
        &updates,
        &ends,
    );
    assert_eq!(
        String::from_utf8(actual).unwrap(),
        String::from_utf8(expected).unwrap()
    );
}

#[tokio::test]
async fn attempt_retains_root_advancement_when_timestamp_fails() {
    let newer = Fixture::new(Spec {
        rotated: true,
        ..Spec::default()
    })
    .await;
    corrupt_signature(&newer, "timestamp.json");
    let attempt = compare_attempt(newer.request(None)).await;
    assert!(attempt.result.is_err());
    let checkpoint = attempt.checkpoint.expect("authenticated root progression");
    compare_progress(&newer, None, &checkpoint, false);
    assert_eq!(checkpoint.root_version().unwrap(), 2);
    let wire: Value = serde_json::from_slice(&checkpoint.to_json().unwrap()).unwrap();
    assert_eq!(wire["state"]["schema_version"], 2);
    assert_eq!(wire["state"]["timestamp_version"], 0);
    assert_eq!(wire["state"]["snapshot_version"], 0);
    assert_eq!(wire["state"]["role_versions"], json!({}));
    let checkpoint =
        Checkpoint::from_json(&checkpoint.to_json().unwrap(), &Limits::default()).unwrap();
    let old = Fixture::new(Spec::default()).await;
    assert!(
        compare_attempt(old.request(Some(checkpoint.clone())))
            .await
            .result
            .is_err()
    );
    let valid = Fixture::new(Spec {
        rotated: true,
        ..Spec::default()
    })
    .await;
    fs::remove_file(valid.dir.path().join("metadata/1.root.json")).unwrap();
    fs::remove_file(valid.dir.path().join("metadata/2.root.json")).unwrap();
    assert_eq!(
        compare_attempt(valid.request(Some(checkpoint)))
            .await
            .result
            .unwrap()
            .bytes,
        PAYLOAD
    );
}

#[tokio::test]
async fn attempt_retains_timestamp_and_snapshot_pin_when_snapshot_body_fails() {
    let old = Fixture::new(Spec::default()).await;
    let previous = compare_target(old.request(None)).await.unwrap().checkpoint;
    let newer = Fixture::new(version_two()).await;
    corrupt_signature(&newer, "snapshot.json");
    let attempt = compare_attempt(newer.request(Some(previous.clone()))).await;
    assert!(attempt.result.is_err());
    let checkpoint = attempt.checkpoint.unwrap();
    compare_progress(&newer, Some(&previous), &checkpoint, false);
    let wire: Value = serde_json::from_slice(&checkpoint.to_json().unwrap()).unwrap();
    assert_eq!(wire["state"]["timestamp_version"], 2);
    assert_eq!(wire["state"]["snapshot_version"], 2);
    assert_eq!(wire["state"]["role_versions"]["packages.json"], 1);
    assert!(
        compare_attempt(old.request(Some(checkpoint.clone())))
            .await
            .result
            .is_err()
    );
    let rollback_pin = Fixture::new(Spec {
        versions: Versions {
            timestamp: 3,
            snapshot: 1,
            targets: 3,
            delegated: 3,
        },
        ..Spec::default()
    })
    .await;
    let replay = compare_attempt(rollback_pin.request(Some(checkpoint.clone()))).await;
    assert!(
        replay
            .result
            .unwrap_err()
            .to_string()
            .contains("pinned snapshot rollback")
    );
    let valid = Fixture::new(version_two()).await;
    compare_attempt(valid.request(Some(checkpoint)))
        .await
        .result
        .unwrap();
}

#[tokio::test]
async fn attempt_retains_snapshot_role_floors_when_delegation_or_target_fails() {
    for fail_delegation in [true, false] {
        let old = Fixture::new(Spec::default()).await;
        let previous = compare_target(old.request(None)).await.unwrap().checkpoint;
        let newer = Fixture::new(version_two()).await;
        if fail_delegation {
            corrupt_signature(&newer, "packages.json");
        } else {
            fs::write(
                newer.dir.path().join("targets/pkg/artifact.bin"),
                b"corrupt",
            )
            .unwrap();
        }
        let attempt = compare_attempt(newer.request(Some(previous.clone()))).await;
        assert!(attempt.result.is_err());
        let checkpoint = attempt.checkpoint.unwrap();
        compare_progress(&newer, Some(&previous), &checkpoint, false);
        let wire: Value = serde_json::from_slice(&checkpoint.to_json().unwrap()).unwrap();
        assert_eq!(wire["state"]["timestamp_version"], 2);
        assert_eq!(wire["state"]["snapshot_version"], 2);
        assert_eq!(wire["state"]["role_versions"]["packages.json"], 2);
        assert!(
            compare_attempt(old.request(Some(checkpoint.clone())))
                .await
                .result
                .is_err()
        );
        let rollback = Fixture::new(Spec {
            versions: Versions {
                timestamp: 3,
                snapshot: 3,
                targets: 3,
                delegated: 1,
            },
            ..Spec::default()
        })
        .await;
        let replay = compare_attempt(rollback.request(Some(checkpoint))).await;
        assert!(
            replay
                .result
                .unwrap_err()
                .to_string()
                .contains("role rollback")
        );
    }
}

#[tokio::test]
async fn attempt_does_not_promote_unauthenticated_metadata_or_unverified_state() {
    let fixture = Fixture::new(Spec::default()).await;
    corrupt_signature(&fixture, "timestamp.json");
    let attempt = compare_attempt(fixture.request(None)).await;
    assert!(attempt.result.is_err());
    let checkpoint = attempt.checkpoint.unwrap();
    let valid = Fixture::new(Spec::default()).await;
    let update = compare_attempt(valid.request(Some(checkpoint)))
        .await
        .result
        .unwrap();
    assert_eq!(update.metadata.timestamp, 1);
    let invalid = edited_checkpoint(
        &update.checkpoint,
        |value| value["state"]["repository_id"] = json!("different-registry"),
        true,
    );
    let attempt = compare_attempt(valid.request(Some(invalid))).await;
    assert!(attempt.result.is_err());
    assert!(attempt.checkpoint.is_none());
    let legacy = edited_checkpoint(
        &update.checkpoint,
        |value| value["state"]["schema_version"] = json!(1),
        true,
    );
    compare_attempt(valid.request(Some(legacy)))
        .await
        .result
        .unwrap();
}

#[tokio::test]
async fn checkpoint_budget_is_reserved_before_remote_root_authentication() {
    let bad = Fixture::new(Spec::default()).await;
    corrupt_signature(&bad, "timestamp.json");
    let baseline = compare_attempt(bad.request(None)).await.checkpoint.unwrap();
    let newer = Fixture::new(Spec {
        rotated: true,
        ..Spec::default()
    })
    .await;
    let mut request = newer.request(Some(baseline.clone()));
    request.limits.checkpoint_bytes = baseline.to_json().unwrap().len() + 64;
    let local = vesper_loom_tuf::network::vesper::verify_local(&request);
    assert!(
        local
            .result
            .unwrap_err()
            .to_string()
            .contains("checkpoint exceeds limit")
    );
    assert_eq!(local.checkpoint.unwrap().root_version().unwrap(), 1);
    let attempt = compare_attempt(request).await;
    assert!(
        attempt
            .result
            .unwrap_err()
            .to_string()
            .contains("checkpoint exceeds limit")
    );
    assert_eq!(attempt.checkpoint.unwrap().root_version().unwrap(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn durable_network_stops_before_next_request_on_commit_failure() {
    use vesper_loom_tuf::{state::CheckpointStore, updater::update_network_direct};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("registry");
    let store = CheckpointStore::create(&path).unwrap();
    let fixture = Fixture::new(Spec {
        rotated: true,
        ..Spec::default()
    })
    .await;
    let destination = path.join("checkpoint.json");
    let (request, stop) = serve_repository(&fixture, false, fixture.request(None), move |url| {
        assert_eq!(url, "/meta/2.root.json", "fetch after a failed root commit");
        // A directory at the destination prevents atomic file replacement.
        fs::create_dir(&destination).unwrap();
    });
    let error = update_network_direct(store, request).unwrap_err();
    stop();
    assert!(path.join("checkpoint.json").is_dir(), "{error}");
}

#[cfg(unix)]
#[tokio::test]
async fn durable_network_syncs_before_fetch_and_rejects_rollback_after_reopen() {
    use vesper_loom_tuf::{state::CheckpointStore, updater::update_network_direct};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("registry");
    let store = CheckpointStore::create(&path).unwrap();
    let file = path.join("checkpoint.json");
    let newer = Fixture::new(Spec {
        rotated: true,
        ..version_two()
    })
    .await;
    corrupt_signature(&newer, "packages.json");
    let (request, stop) = serve_repository(&newer, false, newer.request(None), move |url| {
        let read = || {
            let wire: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            wire["state"].clone()
        };
        match url {
            "/meta/3.root.json" => assert_eq!(read()["roots"].as_array().unwrap().len(), 2),
            "/meta/snapshot.json" => assert_eq!(read()["timestamp_version"], 2),
            "/meta/targets.json" | "/meta/packages.json" => {
                assert_eq!(read()["role_versions"]["packages.json"], 2);
            }
            _ => {}
        }
    });
    assert!(update_network_direct(store, request).is_err());
    stop();
    let old = Fixture::new(Spec {
        rotated: true,
        ..Spec::default()
    })
    .await;
    let (request, stop) = serve_repository(&old, false, old.request(None), |url| {
        assert_ne!(url, "/meta/snapshot.json", "read after timestamp rollback");
    });
    assert!(update_network_direct(CheckpointStore::open(&path).unwrap(), request).is_err());
    stop();
    let valid = Fixture::new(Spec {
        rotated: true,
        ..version_two()
    })
    .await;
    let (request, stop) = serve_repository(&valid, false, valid.request(None), |_| {});
    let update = update_network_direct(CheckpointStore::open(&path).unwrap(), request).unwrap();
    stop();
    assert_eq!(update.bytes, PAYLOAD);
    let current = CheckpointStore::open(&path)
        .unwrap()
        .load_checkpoint(&Limits::default())
        .unwrap()
        .unwrap();
    assert_eq!(
        current.to_json().unwrap(),
        update.checkpoint.to_json().unwrap()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn store_persists_failure_progress_across_reopen_then_allows_verified_success() {
    use vesper_loom_tuf::state::CheckpointStore;
    let state_root = tempfile::tempdir().unwrap();
    let path = state_root.path().join("registry");
    let limits = Limits::default();
    let mut store = CheckpointStore::create(&path).unwrap();
    let newer = Fixture::new(version_two()).await;
    corrupt_signature(&newer, "packages.json");
    let attempt = compare_attempt(newer.request(store.load_checkpoint(&limits).unwrap())).await;
    assert!(attempt.result.is_err());
    store
        .commit_checkpoint(&attempt.checkpoint.unwrap(), &limits)
        .unwrap();
    drop(store);
    let mut store = CheckpointStore::open(&path).unwrap();
    let old = Fixture::new(Spec::default()).await;
    let attempt = compare_attempt(old.request(store.load_checkpoint(&limits).unwrap())).await;
    assert!(attempt.result.is_err());
    store
        .commit_checkpoint(&attempt.checkpoint.unwrap(), &limits)
        .unwrap();
    drop(store);
    let mut store = CheckpointStore::open(&path).unwrap();
    let valid = Fixture::new(version_two()).await;
    let attempt = compare_attempt(valid.request(store.load_checkpoint(&limits).unwrap())).await;
    assert_eq!(attempt.result.unwrap().bytes, PAYLOAD);
    store
        .commit_checkpoint(&attempt.checkpoint.unwrap(), &limits)
        .unwrap();
    drop(store);
    let store = CheckpointStore::open(&path).unwrap();
    let attempt = compare_attempt(valid.request(store.load_checkpoint(&limits).unwrap())).await;
    assert_eq!(attempt.result.unwrap().bytes, PAYLOAD);
}

#[tokio::test]
async fn source_directory_spaces_do_not_require_encoded_temporary_paths() {
    let fixture = Fixture::new(Spec::default()).await;
    let metadata = fixture.dir.path().join("metadata with space é %");
    let targets = fixture.dir.path().join("targets with space é %");
    fs::rename(fixture.dir.path().join("metadata"), &metadata).unwrap();
    fs::rename(fixture.dir.path().join("targets"), &targets).unwrap();
    let mut request = fixture.request(None);
    request.metadata_dir = metadata;
    request.targets_dir = targets;
    compare_attempt(request).await.result.unwrap();
}

#[tokio::test]
#[ignore = "requires TUF_FIXTURES pointing to tough/tests/data"]
async fn external_artifacts_match_tough() {
    use tough::{IntoVec, TargetName};
    let corpus =
        std::path::PathBuf::from(std::env::var_os("TUF_FIXTURES").expect("set TUF_FIXTURES"));
    let mut accepted = 0;
    let mut rejected = 0;
    for (repository, queries) in [
        (
            "tuf-reference-impl",
            &["file1.txt", "file2.txt", "file3.txt"][..],
        ),
        ("consistent-snapshots", &["data1.txt", "data2.txt"][..]),
        ("dubious-role-names", &["1.txt", "2.txt"][..]),
        (
            "safe-target-paths",
            &[
                "data1.txt",
                "foo/bar/data2.txt",
                "delegated/subdir/data3.txt",
            ][..],
        ),
    ] {
        let dir = corpus.join(repository);
        let meta = dir.join("metadata");
        let root = fs::read(meta.join("1.root.json")).unwrap();
        let backend = tough::RepositoryLoader::new(
            &root,
            url::Url::from_directory_path(&meta).unwrap(),
            url::Url::from_directory_path(dir.join("targets")).unwrap(),
        )
        .transport(tough::FilesystemTransport)
        .expiration_enforcement(tough::ExpirationEnforcement::Safe)
        .load()
        .await
        .unwrap();
        let stamp = fs::read(meta.join("timestamp.json")).unwrap();
        let metadata_path = |version: u64, role: &str| {
            let encoded = vesper_loom_tuf::percent_encode_role(role);
            if backend.root().signed.consistent_snapshot {
                meta.join(format!("{version}.{encoded}.json"))
            } else {
                meta.join(format!("{encoded}.json"))
            }
        };
        let snap = fs::read(metadata_path(
            backend.snapshot().signed.version.get(),
            "snapshot",
        ))
        .unwrap();
        let mut names = Vec::new();
        let mut name_ends = Vec::new();
        let mut docs = Vec::new();
        let mut doc_ends = Vec::new();
        let mut roles = vec!["targets"];
        for name in backend.snapshot().signed.meta.keys() {
            if name != "targets.json" && name != "root.json" {
                roles.push(name.strip_suffix(".json").unwrap());
            }
        }
        for name in roles {
            let version = backend.snapshot().signed.meta[&format!("{name}.json")]
                .version
                .get();
            names.extend_from_slice(name.as_bytes());
            name_ends.push(names.len() as u64);
            docs.extend(fs::read(metadata_path(version, name)).unwrap());
            doc_ends.push(docs.len() as u64);
        }
        for target in queries.iter().copied().chain(["missing.txt"]) {
            let name = TargetName::new(target).unwrap();
            let clock = jiff::Timestamp::now().to_string();
            let limits = Limits::default();
            let check = |data: &[u8]| {
                binding::tuf_verify_artifact(
                    &root,
                    &stamp,
                    &snap,
                    &clock,
                    repository,
                    &[],
                    &lookup_limits(&limits),
                    &[],
                    &[],
                    target,
                    &names,
                    &name_ends,
                    &docs,
                    &doc_ends,
                    data,
                    limits.target_bytes,
                )
            };
            if let Some(stream) = backend.read_target(&name).await.unwrap() {
                let mut data = stream.into_vec().await.unwrap();
                assert!(check(&data), "{repository}/{target}");
                accepted += 1;
                let mut altered = data.clone();
                altered[0] ^= 1;
                assert!(!check(&altered), "{repository}/{target} altered");
                rejected += 1;
                data.push(0);
                assert!(!check(&data), "{repository}/{target} extended");
                rejected += 1;
            } else {
                assert_eq!(
                    binding::tuf_authenticated_target(
                        &root,
                        &stamp,
                        &snap,
                        &clock,
                        repository,
                        &[],
                        &lookup_limits(&limits),
                        &[],
                        &[],
                        target,
                        &names,
                        &name_ends,
                        &docs,
                        &doc_ends,
                    ),
                    0,
                    "{repository}/{target}"
                );
                rejected += 1;
            }
        }
    }
    assert_eq!((accepted, rejected), (7, 21));
    eprintln!("external artifacts accepted={accepted} rejected={rejected} diffs=0");
}

async fn raw_tough_repository(fixture: &Fixture) -> tough::Repository {
    tough::RepositoryLoader::new(
        &fixture.bootstrap,
        url::Url::from_directory_path(fixture.dir.path().join("metadata")).unwrap(),
        url::Url::from_directory_path(fixture.dir.path().join("targets")).unwrap(),
    )
    .transport(tough::FilesystemTransport)
    .expiration_enforcement(tough::ExpirationEnforcement::Safe)
    .load()
    .await
    .unwrap()
}

#[tokio::test]
async fn exact_metadata_lengths_reject_larger_signed_pins_and_retain_error_progress() {
    use tough::IntoVec;
    for consistent in [false, true] {
        for which in 0..3 {
            let old = Fixture::new(Spec {
                consistent,
                ..Spec::default()
            })
            .await;
            let previous = compare_attempt(old.request(None))
                .await
                .result
                .unwrap()
                .checkpoint;
            let mut spec = version_two();
            spec.consistent = consistent;
            match which {
                0 => spec.snapshot_length_delta = 1,
                1 => spec.targets_length_delta = 1,
                _ => spec.delegated_length_delta = 1,
            }
            let fixture = Fixture::new(spec).await;
            // Independent confirmation: Tough 0.24 accepts all three larger length pins,
            // despite matching signatures/hashes, and returns the valid target bytes.
            let backend = raw_tough_repository(&fixture).await;
            let name = tough::TargetName::new("pkg/artifact.bin").unwrap();
            assert_eq!(
                backend
                    .read_target(&name)
                    .await
                    .unwrap()
                    .unwrap()
                    .into_vec()
                    .await
                    .unwrap(),
                PAYLOAD
            );
            let request = fixture.request(Some(previous));
            let candidate = vesper_loom_tuf::network::vesper::verify_local(&request);
            assert!(candidate.result.is_err());
            let attempt = compare_attempt(request).await;
            let error = attempt.result.unwrap_err().to_string();
            let role = match which {
                0 => "snapshot.json",
                1 => "targets.json",
                _ => "packages.json",
            };
            assert!(
                error.contains(&format!("metadata length differs from signed pin: {role}")),
                "{error}"
            );
            let checkpoint = attempt.checkpoint.unwrap();
            let wire: Value = serde_json::from_slice(&checkpoint.to_json().unwrap()).unwrap();
            let local: Value =
                serde_json::from_slice(&candidate.checkpoint.unwrap().to_json().unwrap()).unwrap();
            for field in [
                "roots",
                "timestamp_version",
                "snapshot_version",
                "role_versions",
            ] {
                assert_eq!(
                    local["state"][field], wire["state"][field],
                    "{consistent} {role} {field}"
                );
            }
            assert_eq!(wire["state"]["timestamp_version"], 2);
            assert_eq!(wire["state"]["snapshot_version"], 2);
            assert_eq!(
                wire["state"]["role_versions"]["packages.json"],
                if which == 0 { 1 } else { 2 }
            );
            assert!(
                compare_attempt(old.request(Some(checkpoint.clone())))
                    .await
                    .result
                    .is_err()
            );
            let valid = Fixture::new(Spec {
                consistent,
                ..version_two()
            })
            .await;
            assert_eq!(
                compare_attempt(valid.request(Some(checkpoint)))
                    .await
                    .result
                    .unwrap()
                    .bytes,
                PAYLOAD
            );
        }
    }
}

#[tokio::test]
async fn unicode_target_names_are_rejected_explicitly_and_supported_ascii_names_work() {
    let fixture = Fixture::new(Spec {
        target_name: Some("pkg/é.bin"),
        ..Spec::default()
    })
    .await;
    let backend = raw_tough_repository(&fixture).await;
    let name = tough::TargetName::new("pkg/é.bin").unwrap();
    // The metadata is real and valid; Tough preserves the escaped leaf name and cannot open it.
    backend.targets().signed.find_target(&name, false).unwrap();
    assert!(backend.read_target(&name).await.is_err());
    let attempt = compare_attempt(fixture.request(None)).await;
    assert!(
        attempt
            .result
            .unwrap_err()
            .to_string()
            .contains("supported ASCII relative path")
    );
    assert!(attempt.checkpoint.is_none());
    let valid = Fixture::new(Spec {
        target_name: Some("pkg/@example+v1~.bin"),
        ..Spec::default()
    })
    .await;
    assert_eq!(
        compare_attempt(valid.request(None))
            .await
            .result
            .unwrap()
            .bytes,
        PAYLOAD
    );
    for name in ["pkg/name space.bin", "pkg/[name].bin", "pkg/naïve.bin"] {
        let mut request = valid.request(None);
        request.target_name = name.into();
        assert!(
            compare_attempt(request)
                .await
                .result
                .unwrap_err()
                .to_string()
                .contains("supported ASCII relative path")
        );
    }
}

#[cfg(unix)]
#[test]
fn owned_updater_persists_failure_floors_rejects_replay_and_commits_success() {
    exercise_owned_update(vesper_loom_tuf::updater::start_update);
}

#[cfg(unix)]
#[test]
fn direct_owned_update_persists_failure_floors_rejects_replay_and_commits_success() {
    exercise_owned_update(vesper_loom_tuf::updater::start_update_direct);
}

#[cfg(unix)]
fn exercise_owned_update(
    start_update: fn(
        vesper_loom_tuf::state::CheckpointStore,
        vesper_loom_tuf::updater::UpdateRequest,
    ) -> Result<
        vesper_loom_tuf::updater::UpdateHandle,
        vesper_loom_tuf::updater::StartError,
    >,
) {
    use vesper_loom_tuf::{state::CheckpointStore, updater::UpdateRequest};
    fn request(fixture: &Fixture) -> UpdateRequest {
        let local = fixture.request(None);
        UpdateRequest {
            repository_id: local.repository_id,
            bootstrap_root: local.bootstrap_root,
            metadata_dir: local.metadata_dir,
            targets_dir: local.targets_dir,
            target_name: local.target_name,
            limits: local.limits,
        }
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("owned-state");
    let newer = runtime.block_on(Fixture::new(version_two()));
    corrupt_signature(&newer, "packages.json");
    let error = start_update(CheckpointStore::create(&path).unwrap(), request(&newer))
        .unwrap()
        .wait()
        .unwrap_err();
    assert!(error.to_string().contains("verification"));
    let store = CheckpointStore::open(&path).unwrap();
    let limits = Limits::default();
    let checkpoint = store.load_checkpoint(&limits).unwrap().unwrap();
    let wire: Value = serde_json::from_slice(&checkpoint.to_json().unwrap()).unwrap();
    assert_eq!(wire["state"]["timestamp_version"], 2);
    assert_eq!(wire["state"]["role_versions"]["packages.json"], 2);
    let old = runtime.block_on(Fixture::new(Spec::default()));
    assert!(start_update(store, request(&old)).unwrap().wait().is_err());
    let valid = runtime.block_on(Fixture::new(version_two()));
    let update = start_update(CheckpointStore::open(&path).unwrap(), request(&valid))
        .unwrap()
        .wait()
        .unwrap();
    assert_eq!(update.bytes, PAYLOAD);
    let stored = CheckpointStore::open(&path)
        .unwrap()
        .load_checkpoint(&limits)
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.to_json().unwrap(),
        update.checkpoint.to_json().unwrap()
    );
}
