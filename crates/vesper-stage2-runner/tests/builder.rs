//! A port builder on the native runner. The builder component (what
//! `port-builder.wasm` is before `wac plug` adds the Cranelift component)
//! imports `vesper:cranelift/vcl`; the runner serves those imports over the
//! linked shim. The object must be deterministic, and when a composed
//! builder and a wasmtime CLI are named it must equal the one the component
//! path builds.
//!
//! Both are inputs the Bazel graph builds (the builder is the port-builder
//! Stage 2 output), so the test names them by environment variable and does
//! nothing when they are not set.
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_stage2_runner::component::first_core_module;
use vesper_stage2_runner::{RunOptions, run};

/// The uncomposed port builder component.
const BUILDER_ENV: &str = "VESPER_PORT_BUILDER";
/// The same builder composed with the Cranelift component.
const COMPOSED_ENV: &str = "VESPER_PORT_BUILDER_COMPOSED";
/// A `wasmtime` CLI that runs the composed builder.
const WASMTIME_ENV: &str = "VESPER_WASMTIME";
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

    let (Ok(composed), Ok(wasmtime)) = (std::env::var(COMPOSED_ENV), std::env::var(WASMTIME_ENV))
    else {
        return;
    };
    let reference = fresh("ref");
    let mut cmd = Command::new(wasmtime);
    cmd.arg("run")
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
