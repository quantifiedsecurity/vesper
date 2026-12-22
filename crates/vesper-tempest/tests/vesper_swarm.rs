//! The Vesper swarm coordinator (`packages/vesper-tempest-coordinator`)
//! against the Rust one (`vesper_tempest::run`).
//!
//! Both speak the same framed TCP protocol to replica processes: the Rust
//! `vesper-tempest --replica ..` or the Vesper
//! `packages/vesper-tempest-replica`. For every cluster size and seed the
//! Vesper coordinator's standard output must equal the JSON of the report of
//! the Rust coordinator over Rust replicas, and the history file it writes
//! must equal that report's wire history, byte for byte, over either kind of
//! replica.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one
//! the test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is
//! set).
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_tempest::{MAX_PREFIX_BYTES, run};

const REPLICA_NAME: &str = env!("CARGO_BIN_EXE_vesper-tempest");
const COMPILER_ENV: &str = "VESPER_COMPILER";
const PACKAGE: &str = "packages/vesper-tempest-coordinator";
const REPLICA_PACKAGE: &str = "packages/vesper-tempest-replica";
const CLUSTERS: [u32; 3] = [3, 5, 7];
const REJECTED_CLUSTERS: [u32; 6] = [0, 1, 2, 4, 8, u32::MAX];
const LARGEST_SEED: u64 = u64::MAX;

fn compiler() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os(COMPILER_ENV).filter(|path| !path.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let name = format!("vesper{}", std::env::consts::EXE_SUFFIX);
    std::env::var_os("PATH")
        .and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(&name))
                .find(|candidate| candidate.is_file())
        })
        .ok_or_else(|| format!("no `vesper` on PATH and {COMPILER_ENV} is unset"))
}

/// The replica executable's path. Under Bazel the name has no directory and
/// is found on `PATH`, which the Vesper coordinator does not search.
fn replica() -> PathBuf {
    let name = Path::new(REPLICA_NAME);
    if name.components().count() > 1 {
        return fs::canonicalize(name).unwrap();
    }
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("no {REPLICA_NAME} on PATH"))
}

fn package(name: &str) -> PathBuf {
    for base in [
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from("."),
    ] {
        let dir = base.join(name);
        if dir.is_dir() {
            return fs::canonicalize(dir).unwrap();
        }
    }
    panic!("no {name} beside the test")
}

/// The package `name` built into a scratch directory, or `None` to skip.
fn build(scratch: &Path, name: &str) -> Option<PathBuf> {
    // The system bindings of both packages are the Linux ones.
    if !cfg!(target_os = "linux") {
        eprintln!("skipped: {name} binds Linux system calls");
        return None;
    }
    let compiler = match compiler() {
        Ok(path) => path,
        Err(why) => {
            assert!(
                std::env::var_os("TEST_SRCDIR").is_none(),
                "no shipped compiler under Bazel: {why}"
            );
            eprintln!("skipped: {why}");
            return None;
        }
    };
    let exe = scratch.join(format!(
        "{}{}",
        Path::new(name).file_name().unwrap().to_string_lossy(),
        std::env::consts::EXE_SUFFIX
    ));
    let built = Command::new(compiler)
        .arg("build")
        .arg(package(name))
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "vesper build {name}: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    Some(exe)
}

/// The Rust coordinator over `reference` replicas against the Vesper one over
/// `replica`.
fn compare(
    coordinator: &Path,
    reference: &Path,
    replica: &Path,
    scratch: &Path,
    nodes: u32,
    seed: u64,
) {
    let expected = run(reference, nodes, seed)
        .unwrap_or_else(|e| panic!("Rust coordinator, nodes {nodes}, seed {seed}: {e:#}"));
    let history = scratch.join(format!("history-{nodes}-{seed}.bin"));
    let output = Command::new(coordinator)
        .arg(replica)
        .arg(nodes.to_string())
        .arg(seed.to_string())
        .arg(&history)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "nodes {nodes}, seed {seed}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        serde_json::to_string(&expected).unwrap(),
        "report differs: nodes {nodes}, seed {seed}"
    );
    assert_eq!(
        fs::read(&history).unwrap(),
        expected.wire_history,
        "history differs: nodes {nodes}, seed {seed}"
    );
}

#[test]
fn vesper_coordinator_reports_what_the_rust_one_does() {
    let dir = tempfile::tempdir().unwrap();
    let Some(coordinator) = build(dir.path(), PACKAGE) else {
        return;
    };
    let replica = replica();
    for nodes in CLUSTERS {
        for seed in (0..MAX_PREFIX_BYTES).chain([LARGEST_SEED]) {
            compare(&coordinator, &replica, &replica, dir.path(), nodes, seed);
        }
    }
}

#[test]
fn vesper_swarm_over_vesper_replicas_reports_what_the_rust_one_does() {
    let dir = tempfile::tempdir().unwrap();
    let Some(coordinator) = build(dir.path(), PACKAGE) else {
        return;
    };
    let Some(vesper_replica) = build(dir.path(), REPLICA_PACKAGE) else {
        return;
    };
    let replica = replica();
    for nodes in CLUSTERS {
        for seed in (0..MAX_PREFIX_BYTES).chain([LARGEST_SEED]) {
            compare(
                &coordinator,
                &replica,
                &vesper_replica,
                dir.path(),
                nodes,
                seed,
            );
        }
    }
}

#[test]
fn vesper_coordinator_refuses_unsupported_cluster_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let Some(coordinator) = build(dir.path(), PACKAGE) else {
        return;
    };
    let replica = replica();
    for nodes in REJECTED_CLUSTERS {
        assert!(run(&replica, nodes, 1).is_err());
        let output = Command::new(&coordinator)
            .arg(&replica)
            .arg(nodes.to_string())
            .arg("1")
            .output()
            .unwrap();
        assert!(!output.status.success(), "nodes {nodes} ran");
        assert!(output.stdout.is_empty());
    }
}
