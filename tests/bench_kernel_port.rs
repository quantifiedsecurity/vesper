//! Migration oracle for #7074. Load an actual compiler-emitted library
//! through Vesper, exercise all three scalar return ABIs and time ABBA windows.
#![cfg(any(target_os = "linux", target_os = "macos"))]
mod std_io_support;

use std::{fs, process::Command};
use std_io_support::{Temp, word};
use vesper::{ffi_lowering, native::export as native_export, packages};

const SOURCE: &str = r#"
pub fn integer() -> i64 { -128 }
pub fn natural() -> u64 { 255 }
pub fn single() -> f32 { 1.25f32 }
pub fn double() -> f64 { -3.5f64 }
pub fn flag() -> i64 { 1 }
pub fn empty() -> i64 { 0 }
"#;

const DRIVER: &str = r#"
use @vesper/bench-time::{measure, Measurement};
use @vesper/tool-bench::{Config, Failure, Arm};
use @vesper/bench-kernel::{MAX_RUNS, KernelError, Scalar, ReturnKind, WordKind, Width, load_linked, invoke, run_count, unload};

fn check(in name: Str, kind: ReturnKind, expected: Result[Scalar, KernelError]) -> bool eff [Ffi[BenchImage]] {
    let mut loaded = match load_linked(in IMAGE_PATH.as_bytes(), in name.as_bytes(), kind) {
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
    let mut loaded = match load_linked(in IMAGE_PATH.as_bytes(), in "vesper_demo_flag".as_bytes(), kind) {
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
    match load_linked(in "relative".as_bytes(), in "absent".as_bytes(), signed) {
        Result::Err(KernelError::ImageUnavailable) => 0,
        Result::Err(_) => 13,
        Result::Ok(image) => { let _ = unload(sink image); 14 },
    }
}

fn experiment(kind: ReturnKind, epochs: usize) -> bool eff [Ffi[BenchImage], Ffi[StdProcess]] {
    let mut baseline = match load_linked(
        in IMAGE_PATH.as_bytes(),
        in "vesper_demo_integer".as_bytes(),
        ReturnKind::Word(WordKind::Signed(Width::Bits8))
    ) {
        Result::Ok(k) => k,
        Result::Err(_) => return false,
    };
    let candidate = match load_linked(
        in IMAGE_PATH.as_bytes(),
        in "vesper_demo_natural".as_bytes(),
        kind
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

pub fn check_windows() -> u64 eff [Ffi[BenchImage], Ffi[StdProcess]] {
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
"#;

unsafe extern "C" {
    fn dlopen(path: *const std::ffi::c_char, flags: i32) -> *mut std::ffi::c_void;
    fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char)
    -> *mut std::ffi::c_void;
    fn dlclose(handle: *mut std::ffi::c_void) -> i32;
}

#[test]
fn calls_compiled_scalar_entries_in_both_jit_modes() {
    if !std_io_support::jit_host() {
        return;
    }
    let temp = Temp::new("bench-kernel");
    let dir = temp.path().canonicalize().unwrap();
    let library = native_export::compile_source(
        "demo.ves",
        SOURCE,
        &native_export::LibraryOptions {
            library: "demo",
            target: None,
            optimize: true,
        },
    )
    .unwrap();
    let object = dir.join("demo.o");
    fs::write(&object, library.object).unwrap();
    let image = dir.join("demo image.so");
    let mode = if cfg!(target_os = "macos") {
        "-dynamiclib"
    } else {
        "-shared"
    };
    let status = Command::new("cc")
        .arg(mode)
        .arg(&object)
        .arg("-o")
        .arg(&image)
        .status()
        .unwrap();
    assert!(status.success());

    let kernel = fs::canonicalize("packages/vesper-bench-kernel").unwrap();
    let timing = kernel.join("timing");
    let runner = fs::canonicalize("packages/vesper-tool-bench").unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Loom.toml"),
        format!(
            r#"[package]
name = "@test/bench-kernel"
version = "0.1.0"
edition = "2026"

[dependencies]
"@vesper/bench-time" = {{ version = "^0.1", path = {timing:?} }}
"@vesper/tool-bench" = {{ version = "^0.1", path = {runner:?} }}
"@vesper/bench-kernel" = {{ version = "^0.1", path = {kernel:?} }}
"#
        ),
    )
    .unwrap();
    let source = DRIVER.replace("IMAGE_PATH", &format!("{image:?}"));
    fs::write(dir.join("src/lib.ves"), source).unwrap();
    let assembled = packages::load(&dir).unwrap();
    assert!(
        assembled.ok(),
        "{:?} {:?}",
        assembled.diagnostics,
        assembled.manifest_errors
    );
    let imports = assembled.imports(None).unwrap();
    let checked = ffi_lowering::check_module(&assembled.module, &imports)
        .unwrap_or_else(|e| panic!("{e}: {:?}", e.diagnostics));
    let mut symbols = std_io_support::symbols();
    symbols.extend([
        ("dlopen", dlopen as *const u8),
        ("dlsym", dlsym as *const u8),
        ("dlclose", dlclose as *const u8),
    ]);
    for optimize in [false, true] {
        for entry in ["check_kernels", "check_windows"] {
            let result = checked.jit_with_options(entry, &symbols, optimize).unwrap();
            assert_eq!(word(&result), 0, "entry={entry} optimize={optimize}");
        }
    }
}
