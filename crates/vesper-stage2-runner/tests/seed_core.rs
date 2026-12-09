//! The committed Stage 2 seed, run two ways on the same inputs: as a WASI 0.2
//! component under Wasmtime's component-model WASI, and as its first core
//! module under this crate's lowered WASI host. Both must write the same
//! bytes. That is the decision this crate rests on: Stage 2 needs no
//! component model to run, so it can run on shared memories and threads.
use std::path::{Path, PathBuf};
use vesper_stage2_runner::component::first_core_module;
use vesper_stage2_runner::{RunOptions, run};
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime_wasi::p2::bindings::sync::Command;
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

const SEED: &str = "bootstrap/stage2-seed/stage2.wasm";
/// An LFS pointer is a few hundred bytes; the seed is megabytes.
const MIN_SEED_BYTES: usize = 1 << 20;
const GUEST_REPO: &str = "/repo";
const GUEST_OUT: &str = "/out";
/// Set to also build `@vesper/stage2` itself both ways (a minute or two and
/// about 3 GiB each).
const FULL_ENV: &str = "VESPER_STAGE2_RUNNER_FULL";
/// The fewest corpus programs that must build (the rest may decline, but
/// then both hosts must decline with the same text).
const MIN_BUILT: usize = 1;
/// Corpus programs built both ways.
const EXAMPLES: &[&str] = &["fibonacci.ves", "counter.ves", "closures.ves", "fail.ves"];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn seed() -> Vec<u8> {
    let bytes = std::fs::read(repo().join(SEED)).unwrap();
    assert!(
        bytes.len() > MIN_SEED_BYTES,
        "{SEED} is a Git LFS pointer: run `git lfs pull` or `aspect ci fetch-stage2-seed`"
    );
    bytes
}

struct Host {
    ctx: WasiCtx,
    table: ResourceTable,
}
impl WasiView for Host {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.ctx,
            table: &mut self.table,
        }
    }
}

/// The reference: the component, run through `wasi:cli/run`.
fn run_component(seed: &[u8], out_dir: &Path, package: &str, out: &str) {
    let mut cfg = wasmtime::Config::new();
    cfg.wasm_component_model(true);
    let engine = wasmtime::Engine::new(&cfg).unwrap();
    let component = Component::new(&engine, seed).unwrap();
    let mut linker = Linker::<Host>::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker).unwrap();
    let mut b = WasiCtxBuilder::new();
    b.args(&["stage2", package, out, "main"]);
    b.preopened_dir(repo(), ".", wasmtime_wasi::FsPerms::ReadWrite)
        .unwrap();
    b.preopened_dir(repo(), GUEST_REPO, wasmtime_wasi::FsPerms::ReadWrite)
        .unwrap();
    b.preopened_dir(out_dir, GUEST_OUT, wasmtime_wasi::FsPerms::ReadWrite)
        .unwrap();
    let mut store = wasmtime::Store::new(
        &engine,
        Host {
            ctx: b.build(),
            table: ResourceTable::new(),
        },
    );
    let command = Command::instantiate(&mut store, &component, &linker).unwrap();
    command
        .wasi_cli_run()
        .call_run(&mut store)
        .unwrap()
        .unwrap();
}

/// This crate: the seed's first core module.
fn run_core(seed: &[u8], out_dir: &Path, package: &str, out: &str) {
    let core = first_core_module(seed).expect("the seed holds a core module");
    let opts = RunOptions {
        args: ["stage2", package, out, "main"].map(String::from).to_vec(),
        dirs: vec![
            (repo(), ".".into()),
            (repo(), GUEST_REPO.into()),
            (out_dir.to_path_buf(), GUEST_OUT.into()),
        ],
        ..RunOptions::default()
    };
    let report = run(core, &opts).expect("the core module runs");
    assert_eq!(report.exit, 0, "stage2 returned an error");
}

/// The module `name` in `dir`, or the text of its `.err.txt`.
fn outcome(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    match std::fs::read(dir.join(name)) {
        Ok(bytes) => Ok(bytes),
        Err(_) => {
            let text = std::fs::read_to_string(dir.join(format!("{name}.err.txt")))
                .unwrap_or_else(|_| panic!("{name}: neither a module nor an error text"));
            Err(text.replace(name, "OUT"))
        }
    }
}

fn fresh(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vesper-stage2-runner-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Builds `package` (a path under the repository) both ways and compares.
fn same_bytes(seed: &[u8], package: &str, tag: &str) {
    let dir = fresh(tag);
    run_component(seed, &dir, package, "/out/component.wasm");
    run_core(seed, &dir, package, "/out/core.wasm");
    let a = std::fs::read(dir.join("component.wasm")).unwrap();
    let b = std::fs::read(dir.join("core.wasm")).unwrap();
    assert!(!a.is_empty());
    assert!(
        a == b,
        "{package}: the component and the core module wrote different bytes ({} vs {})",
        a.len(),
        b.len()
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn corpus_programs_build_to_the_same_bytes() {
    let seed = seed();
    let mut built = 0;
    for example in EXAMPLES {
        let pkg = fresh(&format!("pkg-{example}"));
        std::fs::create_dir_all(pkg.join("src")).unwrap();
        std::fs::copy(
            repo().join("examples").join(example),
            pkg.join("src/main.ves"),
        )
        .unwrap();
        std::fs::write(
            pkg.join("Loom.toml"),
            "[package]\nname = \"probe\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        // The package lives outside the repository, so it is a third
        // preopen of both runs; the helper's `/out` holds the results.
        let dir = fresh(&format!("out-{example}"));
        let guest_pkg = "/out/pkg";
        std::fs::rename(&pkg, dir.join("pkg")).unwrap();
        run_component(&seed, &dir, guest_pkg, "/out/component.wasm");
        run_core(&seed, &dir, guest_pkg, "/out/core.wasm");
        let a = outcome(&dir, "component.wasm");
        let b = outcome(&dir, "core.wasm");
        // Both either wrote the same module or declined with the same text.
        assert_eq!(
            a, b,
            "{example}: the component and the core module disagree"
        );
        built += usize::from(a.is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }
    assert!(built >= MIN_BUILT, "only {built} corpus programs built");
}

#[test]
fn the_compiler_builds_itself_to_the_same_bytes() {
    if std::env::var_os(FULL_ENV).is_none() {
        eprintln!("skipped: set {FULL_ENV}=1 to build @vesper/stage2 both ways");
        return;
    }
    same_bytes(&seed(), "packages/vesper-stage2", "full");
}

#[test]
fn a_missing_package_reports_the_same_error_text() {
    let seed = seed();
    let dir = fresh("missing");
    run_component(&seed, &dir, "/out/no-such-package", "/out/component.wasm");
    run_core(&seed, &dir, "/out/no-such-package", "/out/core.wasm");
    let a = std::fs::read_to_string(dir.join("component.wasm.err.txt")).unwrap();
    let b = std::fs::read_to_string(dir.join("core.wasm.err.txt")).unwrap();
    assert_eq!(
        a.replace("component.wasm", "X"),
        b.replace("core.wasm", "X")
    );
    let _ = std::fs::remove_dir_all(dir);
}
