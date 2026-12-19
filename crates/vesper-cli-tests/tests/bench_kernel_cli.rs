//! A compiler-emitted library loaded through `@vesper/bench-kernel` (#7074),
//! run as a standalone executable: all three scalar return ABIs, the run-count
//! limit and the ABBA windows of `@vesper/tool-bench-kit`.
//!
//! This is `tests/bench_kernel_port.rs` against the compiler under test
//! (#7542). That test linked the Rust compiler and ran the driver on its JIT
//! with host symbols for `dlopen`; the Rust-free compiler has no JIT, so the
//! driver is built as an executable with a `main` and `dlopen` comes from the
//! `.vsys` import of the package.
#![cfg(any(target_os = "linux", target_os = "macos"))]
mod support;
use std::{fs, process::Command};

/// The library the driver loads: one exported function per return kind.
const LIBRARY_SOURCE: &str = r#"
pub fn integer() -> i64 { -128 }
pub fn natural() -> u64 { 255 }
pub fn single() -> f32 { 1.25f32 }
pub fn double() -> f64 { -3.5f64 }
pub fn flag() -> i64 { 1 }
pub fn empty() -> i64 { 0 }
"#;

/// The driver package's `src/lib.ves`; `IMAGE_PATH` is replaced by the
/// quoted path of the shared image.
const DRIVER: &str = r##"
use @vesper/bench-time::{measure, Measurement};
use @vesper/tool-bench-kit::{Config, Failure, Arm};
use @vesper/bench-kernel::{MAX_RUNS, KernelError, Scalar, ReturnKind, WordKind, Width, load_linked, invoke, run_count, unload};

fn check(in name: Str, kind: ReturnKind, expected: Result[Scalar, KernelError]) -> bool eff [Ffi[BenchImage]] {
    let mut loaded = match load_linked(in IMAGE_PATH.as_bytes(), in name.as_bytes(), kind, false) {
        Result::Ok(owner) => owner,
        Result::Err(e) => {
            let error: Result[Scalar, KernelError] = Result::Err(e);
            return error == expected;
        },
    };
    let a = invoke(inout loaded);
    let b = invoke(inout loaded);
    let count = run_count(in loaded);
    let closed = unload(sink loaded);
    let success: Result[Unit, KernelError] = Result::Ok(());
    count == 2 && a == expected && b == expected && closed == success
}

fn exhaust_limit(kind: ReturnKind) -> bool eff [Ffi[BenchImage]] {
    let mut loaded = match load_linked(in IMAGE_PATH.as_bytes(), in "vesper_demo_flag".as_bytes(), kind, false) {
        Result::Ok(owner) => owner,
        Result::Err(_) => return false,
    };
    let mut ok = true;
    for i in 0..MAX_RUNS {
        match invoke(inout loaded) {
            Result::Ok(Scalar::Flag(flag)) => { ok = ok && flag; },
            _ => { ok = false; },
        }
    }
    let stopped = match invoke(inout loaded) {
        Result::Err(KernelError::RunLimit) => true,
        _ => false,
    };
    let count = run_count(in loaded);
    match unload(sink loaded) {
        Result::Ok(_) => ok && stopped && count == MAX_RUNS,
        Result::Err(_) => false,
    }
}

pub fn check_kernels() -> u64 eff [Ffi[BenchImage]] {
    let signed = ReturnKind::Word(WordKind::Signed(Width::Bits8));
    let unsigned = ReturnKind::Word(WordKind::Unsigned(Width::Bits8));
    let flag = ReturnKind::Word(WordKind::Boolean);
    let empty = ReturnKind::Word(WordKind::Nothing);
    if !check(in "vesper_demo_integer", signed, Result::Ok(Scalar::Int(-128))) { return 1; }
    if !check(in "vesper_demo_natural", unsigned, Result::Ok(Scalar::UInt(255))) { return 2; }
    if !check(in "vesper_demo_single", ReturnKind::Single, Result::Ok(Scalar::Float32(1.25f32))) { return 3; }
    if !check(in "vesper_demo_double", ReturnKind::Double, Result::Ok(Scalar::Float(-3.5f64))) { return 4; }
    if !check(in "vesper_demo_flag", flag, Result::Ok(Scalar::Flag(true))) { return 5; }
    if !check(in "vesper_demo_empty", empty, Result::Ok(Scalar::Empty)) { return 6; }
    if !check(in "vesper_demo_integer", unsigned, Result::Err(KernelError::NoncanonicalUnsigned)) { return 7; }
    if !check(in "vesper_demo_natural", signed, Result::Err(KernelError::NoncanonicalSigned)) { return 8; }
    if !check(in "vesper_demo_natural", flag, Result::Err(KernelError::NoncanonicalBoolean)) { return 9; }
    if !check(in "vesper_demo_flag", empty, Result::Err(KernelError::NoncanonicalUnit)) { return 10; }
    if !check(in "vesper_demo_absent", signed, Result::Err(KernelError::UnknownEntry)) { return 11; }
    if !exhaust_limit(flag) { return 12; }
    match load_linked(in "relative".as_bytes(), in "absent".as_bytes(), signed, false) {
        Result::Err(KernelError::ImageUnavailable) => 0,
        Result::Err(_) => 13,
        Result::Ok(image) => { let _ = unload(sink image); 14 },
    }
}

fn experiment(kind: ReturnKind, epochs: usize) -> bool eff [Ffi[BenchImage], Ffi[StdProcess], Ffi[PerfSys]] {
    let mut baseline = match load_linked(
        in IMAGE_PATH.as_bytes(),
        in "vesper_demo_integer".as_bytes(),
        ReturnKind::Word(WordKind::Signed(Width::Bits8)),
        false
    ) {
        Result::Ok(k) => k,
        Result::Err(_) => return false,
    };
    let candidate = match load_linked(
        in IMAGE_PATH.as_bytes(),
        in "vesper_demo_natural".as_bytes(),
        kind,
        false
    ) {
        Result::Ok(k) => k,
        Result::Err(_) => {
            let _ = unload(sink baseline);
            return false;
        },
    };
    // A preflight call should not count towards the experiment.
    let preflight = invoke(inout baseline);
    let config = Config {
        epochs: epochs,
        warmup_epochs: 1,
        operations_per_window: 32,
        max_total_calls: 512,
        max_elapsed_nanos: 1000000000,
        layout_seed: 7
    };
    let evidence = measure(sink baseline, sink candidate, config);
    let closed: Result[Unit, KernelError] = Result::Ok(());
    if evidence.baseline.close != closed || evidence.candidate.close != closed {
        return false;
    }
    match preflight {
        Result::Ok(Scalar::Int(n)) => {
            if n != -128 {
                return false;
            }
        },
        _ => return false,
    };
    let base = evidence.baseline;
    let next = evidence.candidate;
    let error = evidence.error;
    match evidence.measurement {
        Measurement::Timed(r) => {
            if r.calls != 384 || r.windows.len() != 12 || r.pairs.len() != 2 || r.elapsed == 0 {
                return false;
            }
            for i in 0..r.windows.len() {
                let w = match r.windows.try_get(i) {
                    Option::Some(v) => v,
                    Option::None => return false,
                };
                if w.invocation.warmup != (i < 4) || w.successful != 32 || w.attempted != 32 {
                    return false;
                }
                let left = match w.invocation.arm {
                    Arm::Baseline => true,
                    Arm::Candidate => false,
                };
                if left != (i % 4 == 0 || i % 4 == 3) {
                    return false;
                }
            }
            epochs == 2
                && kind != ReturnKind::Word(WordKind::Boolean)
                && base.calls == 192
                && next.calls == 192
                && base.last == Option::Some(Scalar::Int(-128))
                && next.last == Option::Some(Scalar::UInt(255))
                && error == Option::None
        },
        Measurement::WindowFailure(Failure::Callback(done, _, _)) =>
            kind == ReturnKind::Word(WordKind::Boolean)
                && done.attempted == 1
                && done.successful == 0
                && base.calls == 32
                && next.calls == 1
                && error == Option::Some(KernelError::NoncanonicalBoolean),
        Measurement::MeasurementFailure(_) => epochs == 0 && base.calls == 0 && next.calls == 0,
        _ => false,
    }
}

pub fn check_windows() -> u64 eff [Ffi[BenchImage], Ffi[StdProcess], Ffi[PerfSys]] {
    let kind = ReturnKind::Word(WordKind::Unsigned(Width::Bits8));
    if !experiment(kind, 2) {
        return 1;
    }
    if !experiment(kind, 0) {
        return 2;
    }
    if !experiment(ReturnKind::Word(WordKind::Boolean), 2) {
        return 3;
    }
    0
}

pub fn main() -> u64 eff [Ffi[BenchImage], Ffi[StdProcess], Ffi[PerfSys]] {
    let kernels = check_kernels();
    if kernels != 0 {
        return kernels;
    }
    check_windows()
}
"##;

const LIBRARY_NAME: &str = "demo";
const IMAGE_FILE: &str = "demo image.so";
/// The linker flag that makes a shared image.
const SHARED_FLAG: &str = if cfg!(target_os = "macos") {
    "-dynamiclib"
} else {
    "-shared"
};

fn scratch() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("vesper-bench-kernel-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    dir.canonicalize().unwrap()
}

// The benchmark driver requires the native BenchImage interface. Check
// the actual package entry points even when the installed tools differ.
#[test]
fn native_tool_options() {
    const INVALID_OPTION: &str = "--invalid-option";
    let root = support::repo_root().join("packages");
    let dir = std::env::temp_dir().join(format!("vesper-tool-options-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for (package, usage) in [
        ("vesper-tool-bench", "Usage: vesper bench FILE"),
        ("vesper-tool-migrate", "Usage: vesper migrate --source"),
    ] {
        let executable = dir.join(package);
        let build = support::vesper()
            .arg("build")
            .arg(root.join(package))
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(build.status.success(), "{package}: {build:?}");
        let help = Command::new(&executable).arg("--help").output().unwrap();
        assert!(help.status.success(), "{package}: {help:?}");
        assert!(
            help.stdout.starts_with(usage.as_bytes()),
            "{package}: {help:?}"
        );
        let invalid = Command::new(&executable)
            .arg(INVALID_OPTION)
            .output()
            .unwrap();
        assert_eq!(invalid.status.code(), Some(1), "{package}: {invalid:?}");
        assert!(String::from_utf8_lossy(&invalid.stderr).contains(INVALID_OPTION));
    }
    fs::remove_dir_all(dir).unwrap();
}

// The baseline reader imports native filesystem bindings through the CAS
// store. Exercise its actual revision parser without contacting a repository.
#[test]
fn native_bench_baseline_checks_revision_arguments() {
    const PROBE: &str = r#"
use @vesper/bench-baseline::git::valid_rev;
pub fn main() -> u64 {
    if !valid_rev(in "main") || !valid_rev(in "refs/heads/test") { return 1; }
    if valid_rev(in "") || valid_rev(in "--help") || valid_rev(in "x:y") { return 2; }
    if valid_rev(in "two words") || valid_rev(in "x y") { return 3; }
    0
}
"#;
    let dir = std::env::temp_dir().join(format!("vesper-bench-baseline-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    let package = support::repo_root().join("packages/vesper-git-baseline");
    fs::write(
        dir.join("Loom.toml"),
        format!(
            r#"[package]
name = "@test/bench-baseline"
version = "0.1.0"
edition = "2026"

[dependencies]
"@vesper/bench-baseline" = {{ version = "^0.1", path = {package:?} }}
"#
        ),
    )
    .unwrap();
    fs::write(dir.join("src/lib.ves"), PROBE).unwrap();
    let executable = dir.join("baseline");
    let build = support::vesper()
        .arg("build")
        .arg(&dir)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(executable).output().unwrap();
    assert!(run.status.success(), "revision probe: {run:?}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn compiled_scalar_entries_load_through_the_bench_kernel() {
    let dir = scratch();
    let root = support::repo_root();
    fs::write(dir.join("demo.ves"), LIBRARY_SOURCE).unwrap();
    let built = support::vesper()
        .args(["build", "--lib", "--lib-name", LIBRARY_NAME, "-o"])
        .arg(dir.join("demo.o"))
        .arg(dir.join("demo.ves"))
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let image = dir.join(IMAGE_FILE);
    let linked = Command::new("cc")
        .arg(SHARED_FLAG)
        .arg(dir.join("demo.o"))
        .arg("-o")
        .arg(&image)
        .status()
        .unwrap();
    assert!(linked.success());

    let kernel = root.join("packages/vesper-bench-kernel");
    let timing = kernel.join("timing");
    let runner = root.join("packages/vesper-tool-bench-kit");
    fs::write(
        dir.join("Loom.toml"),
        format!(
            r#"[package]
name = "@test/bench-kernel"
version = "0.1.0"
edition = "2026"

[dependencies]
"@vesper/bench-time" = {{ version = "^0.1", path = {timing:?} }}
"@vesper/tool-bench-kit" = {{ version = "^0.1", path = {runner:?} }}
"@vesper/bench-kernel" = {{ version = "^0.1", path = {kernel:?} }}
"#
        ),
    )
    .unwrap();
    fs::write(
        dir.join("src/lib.ves"),
        DRIVER.replace("IMAGE_PATH", &format!("{image:?}")),
    )
    .unwrap();

    for flags in [&[][..], &["--no-opt"][..]] {
        let exe = dir.join("driver");
        let built = support::vesper()
            .arg("build")
            .arg(&dir)
            .args(flags)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "flags={flags:?}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let run = Command::new(&exe).output().unwrap();
        assert!(
            run.status.success(),
            "flags={flags:?}: exit {:?}\n{}{}",
            run.status.code(),
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
    }
    let _ = fs::remove_dir_all(&dir);
}
