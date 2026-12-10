//! A port builder on the native runner. The builder is either the component
//! `port-builder.wasm` is before `wac plug` adds the Cranelift component, or
//! the threaded core module (`//:port_builder_threaded`, #6984); both import
//! `vesper:cranelift/vcl`, which the runner serves over the linked shim. The
//! object must be deterministic, and when a composed builder is named it
//! must equal the one the component path builds under the Wasmtime CLI.
//!
//! The builders are inputs the Bazel graph builds (the port-builder Stage 2
//! output), so the test names them by environment variable and does nothing
//! when `VESPER_PORT_BUILDER` is not set. Under Bazel the `builder` test of
//! this crate sets it to the threaded builder and the composed one.
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_stage2_runner::component::first_core_module;
use vesper_stage2_runner::{RunOptions, run};

/// The uncomposed port builder component.
const BUILDER_ENV: &str = "VESPER_PORT_BUILDER";
/// The same builder composed with the Cranelift component.
const COMPOSED_ENV: &str = "VESPER_PORT_BUILDER_COMPOSED";
/// A `wasmtime` CLI that runs the composed builder; `wasmtime` on the PATH
/// when it is not set (Bazel puts the pinned one there).
const WASMTIME_ENV: &str = "VESPER_WASMTIME";
const WASMTIME_DEFAULT: &str = "wasmtime";
/// The port the test builds (about 20 s on the component path).
const PORT_CRATE: &str = "crates/vesper-aegis/vesper";
const PORT_LIBRARY: &str = "aegis";
const TARGET: &str = "x86_64-unknown-linux-gnu";
const GUEST_WORK: &str = "/w";
const GUEST_PACKAGE: &str = "/w/in";
/// The builder's heap, in 64 KiB pages (the port builder's setting).
const HEAP_PAGES: &str = "131072";
const HEAP_ENV: &str = "VESPER_STAGE2_HEAP_PAGES";
/// Wasmtime's address-space reservation for the builder's memory.
const MEMORY_RESERVATION: u64 = 16 << 30;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn fresh(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "vesper-stage2-runner-builder-{}-{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let source = repo().join(PORT_CRATE);
    let out = Command::new("cp")
        .arg("-rL")
        .arg(&source)
        .arg(d.join("in"))
        .status()
        .unwrap();
    assert!(out.success());
    d
}

fn builder_args() -> Vec<String> {
    let object = format!("{GUEST_WORK}/{PORT_LIBRARY}.o");
    let iface = format!("{GUEST_WORK}/{PORT_LIBRARY}.iface");
    let binding = format!("{GUEST_WORK}/{PORT_LIBRARY}.binding");
    let status = format!("{GUEST_WORK}/vesper_{PORT_LIBRARY}.status");
    [
        "port-builder",
        GUEST_PACKAGE,
        PORT_LIBRARY,
        TARGET,
        &object,
        &iface,
        &binding,
        &status,
    ]
    .map(String::from)
    .to_vec()
}

fn on_runner(builder: &[u8], tag: &str) -> PathBuf {
    let dir = fresh(tag);
    let core = first_core_module(builder).expect("the builder holds a core module");
    let opts = RunOptions {
        args: builder_args(),
        env: vec![(HEAP_ENV.into(), HEAP_PAGES.into())],
        dirs: vec![(dir.clone(), GUEST_WORK.into())],
        memory_reservation: Some(MEMORY_RESERVATION),
        ..RunOptions::default()
    };
    let report = run(core, &opts).expect("the builder runs");
    assert_eq!(report.exit, 0, "builder exit");
    dir
}

fn read(dir: &Path, name: &str) -> Vec<u8> {
    std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn the_builder_object_is_deterministic_and_matches_the_component_path() {
    let Ok(builder) = std::env::var(BUILDER_ENV) else {
        eprintln!("skipped: {BUILDER_ENV} is not set");
        return;
    };
    let bytes = std::fs::read(builder).unwrap();
    let first = on_runner(&bytes, "a");
    let object = read(&first, &format!("{PORT_LIBRARY}.o"));
    assert!(object.len() > 1024, "object of {} bytes", object.len());
    let second = on_runner(&bytes, "b");
    assert_eq!(object, read(&second, &format!("{PORT_LIBRARY}.o")));

    let Ok(composed) = std::env::var(COMPOSED_ENV) else {
        return;
    };
    let wasmtime = std::env::var(WASMTIME_ENV).unwrap_or_else(|_| WASMTIME_DEFAULT.into());
    let reference = fresh("ref");
    let mut cmd = Command::new(wasmtime);
    // The sandbox cannot write Wasmtime's per-user cache, and a cached
    // compile would hide the cold cost.
    cmd.arg("run")
        .args(["-C", "cache=n"])
        .arg("-O")
        .arg(format!("memory-reservation={MEMORY_RESERVATION}"))
        .arg("--env")
        .arg(format!("{HEAP_ENV}={HEAP_PAGES}"))
        .arg("--dir")
        .arg(format!("{}::{GUEST_WORK}", reference.display()))
        .arg("--argv0")
        .arg("port-builder")
        .arg(composed);
    cmd.args(&builder_args()[1..]);
    assert!(cmd.status().unwrap().success());
    for name in ["o", "iface", "binding"] {
        let file = format!("{PORT_LIBRARY}.{name}");
        assert_eq!(read(&first, &file), read(&reference, &file), "{file}");
    }
}
