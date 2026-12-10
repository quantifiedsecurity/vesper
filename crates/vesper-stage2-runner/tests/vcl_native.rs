//! The `vesper:cranelift/vcl` imports served natively. The seed (run by this
//! crate) builds the shim's own fixtures (crates/vesper-cranelift-sys/tests)
//! into core modules that import the interface; the runner runs them over
//! the linked shim, and what they build must be what the fixtures expect:
//! the pilot's object links with the system C compiler and computes the
//! pilot's answers, and the error paths answer as they do under the
//! component.
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_stage2_runner::component::first_core_module;
use vesper_stage2_runner::vcl::VCL_FUNCTIONS;
use vesper_stage2_runner::{RunOptions, run};

const SEED: &str = "bootstrap/stage2-seed/stage2.wasm";
const MIN_SEED_BYTES: usize = 1 << 20;
const FIXTURES: &str = "crates/vesper-cranelift-sys/tests/fixtures";
const CRANELIFT_PACKAGE: &str = "packages/vesper-cranelift";
const FIXTURE_PACKAGE: &str = "@vesper-test/cranelift-fixture";
const GUEST_REPO: &str = "/repo";
const GUEST_OUT: &str = "/out";
/// The export of a Stage 2 program that returns `main`'s word.
const MAIN_EXPORT: &str = "vesper:program/entry@0.1.0#main";
/// The checked-in WIT the function list must match.
const VCL_WIT: &str = "crates/vesper-cranelift-component/wit/vcl.wit";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn seed_core() -> Vec<u8> {
    let bytes = std::fs::read(repo().join(SEED)).unwrap();
    assert!(
        bytes.len() > MIN_SEED_BYTES,
        "{SEED} is a Git LFS pointer: run `git lfs pull` or `aspect ci fetch-stage2-seed`"
    );
    first_core_module(&bytes)
        .expect("the seed holds a core module")
        .to_vec()
}

fn fresh(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "vesper-stage2-runner-vcl-{}-{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The fixture `file` plus a `main` that calls `entry`, built by the seed.
fn build(seed: &[u8], file: &str, entry: &str) -> Vec<u8> {
    let dir = fresh(&format!("build-{entry}"));
    let package = repo().join(CRANELIFT_PACKAGE);
    let pkg = dir.join("pkg");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    let manifest = std::fs::read_to_string(package.join("Loom.toml"))
        .unwrap()
        .replace("\"@vesper/cranelift\"", &format!("\"{FIXTURE_PACKAGE}\""));
    std::fs::write(pkg.join("Loom.toml"), manifest).unwrap();
    std::fs::copy(package.join("cranelift.vsys"), pkg.join("cranelift.vsys")).unwrap();
    let lib = std::fs::read_to_string(package.join("src/lib.ves")).unwrap();
    let fixture = std::fs::read_to_string(repo().join(FIXTURES).join(file)).unwrap();
    let main = format!("pub fn main() -> u64 eff [Ffi[Cranelift]] {{\n    {entry}()\n}}\n");
    std::fs::write(pkg.join("src/lib.ves"), format!("{lib}\n{fixture}\n{main}")).unwrap();
    let opts = RunOptions {
        args: ["stage2", "/out/pkg", "/out/fixture.wasm", "main"]
            .map(String::from)
            .to_vec(),
        dirs: vec![
            (repo(), ".".into()),
            (repo(), GUEST_REPO.into()),
            (dir.clone(), GUEST_OUT.into()),
        ],
        ..RunOptions::default()
    };
    run(seed, &opts).expect("the seed runs");
    let out = std::fs::read(dir.join("fixture.wasm")).unwrap_or_else(|_| {
        panic!(
            "{entry}: Stage 2 refused the fixture: {}",
            std::fs::read_to_string(dir.join("fixture.wasm.err.txt")).unwrap_or_default()
        )
    });
    let _ = std::fs::remove_dir_all(dir);
    out
}

/// `entry` of `file`, built and run natively; `main`'s word.
fn answer(seed: &[u8], file: &str, entry: &str) -> u64 {
    let component = build(seed, file, entry);
    let core = first_core_module(&component).expect("the fixture holds a core module");
    let opts = RunOptions {
        entry: MAIN_EXPORT.into(),
        ..RunOptions::default()
    };
    run(core, &opts)
        .unwrap_or_else(|e| panic!("{entry}: {e}"))
        .exit as u64
}

fn pilot_arith(a: i64, b: i64) -> i64 {
    a.wrapping_add(b).wrapping_mul(3).wrapping_sub(a ^ b)
}
fn pilot_sum(n: i64) -> i64 {
    (0..n).sum()
}
fn pilot_call(x: i64) -> i64 {
    pilot_arith(x, x + 1) + pilot_sum(x) + 100 * ((x & 3) + 1)
}

#[test]
fn every_vcl_function_has_an_import() {
    let wit = std::fs::read_to_string(repo().join(VCL_WIT)).unwrap();
    let want: Vec<&str> = wit
        .lines()
        .filter_map(|l| l.trim().strip_prefix('%'))
        .filter_map(|r| r.split_once(": func(").map(|(n, _)| n))
        .collect();
    assert_eq!(VCL_FUNCTIONS, want.as_slice());
}

#[test]
fn the_pilot_object_links_and_runs() {
    let seed = seed_core();
    let id = answer(&seed, "pilot.ves", "pilot");
    assert_ne!(id, 0, "the pilot failed to build its object");
    let bytes = vesper_cranelift_sys::take_published(id).expect("published object");
    assert!(bytes.len() > 64, "object of {} bytes", bytes.len());
    let dir = fresh("pilot");
    let object = dir.join("pilot.o");
    std::fs::write(&object, &bytes).unwrap();
    let driver = dir.join("main.c");
    std::fs::write(
        &driver,
        std::fs::read_to_string(repo().join(FIXTURES).join("pilot_main.c")).unwrap(),
    )
    .unwrap();
    let exe = dir.join("pilot");
    let cc = Command::new("cc")
        .arg(&driver)
        .arg(&object)
        .arg("-o")
        .arg(&exe)
        .output();
    let Ok(cc) = cc else {
        eprintln!("no C compiler; link evidence unavailable");
        return;
    };
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let out = Command::new(&exe).output().unwrap();
    assert!(out.status.success());
    let got: Vec<i64> = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .map(|w| w.parse().unwrap())
        .collect();
    let want = vec![
        pilot_arith(7, 5),
        pilot_arith(-9, 1 << 40),
        pilot_sum(0),
        pilot_sum(10),
        pilot_sum(1000),
        pilot_call(4),
        pilot_call(7),
    ];
    assert_eq!(got, want);
}

#[test]
fn error_paths_answer_as_they_do_under_the_component() {
    let seed = seed_core();
    let pilot = "pilot.ves";
    // The verifier's message comes back through the module.
    assert!(answer(&seed, pilot, "invalid_function") > 3);
    // An unknown opcode poisons the builder; later calls are refused.
    assert!(answer(&seed, pilot, "poisoned_builder") > 0);
    // An invalid value in an argument list is an error, not an abort.
    assert!(answer(&seed, pilot, "invalid_argument") > 0);
    // A bad triple: no module, a message.
    assert!(answer(&seed, pilot, "bad_triple") > 0);
    assert!(answer(&seed, pilot, "vectors_and_atomics") > 0);
    // 50 modules, half finished into objects and copied out.
    assert_eq!(answer(&seed, pilot, "churn"), 25);
}
