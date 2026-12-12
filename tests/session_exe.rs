//! The same source through the JIT and a standalone process. When running
//! under Bazel the static archive is a declared input of this test.
#![cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"),
    all(target_os = "macos", target_arch = "aarch64")
))]
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use vesper::{
    check,
    native::session::{self, BuildError},
    parser,
};

const SOURCE: &str = include_str!("fixtures/session_exe/pipe.ves");
const ENTRY: &str = "main";
const COMPILER: &str = env!("CARGO_BIN_EXE_vesper");
const RUNTIME_ENV: &str = "VESPER_PULSE_RT";
const RUNTIME_RUNFILES_DIR: &str = "VESPER_TEST_PULSE_RT_DIR";

fn world(source: &str) -> check::World {
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    checked.world
}

#[test]
fn session_main_imports_the_versioned_driver_on_each_object_format() {
    use object::{Object, ObjectSymbol};
    let w = world(SOURCE);
    let typed = world(include_str!("../examples/native-pulse/ticket_tally.ves"));
    let typed_bindings = session::pulse_bindings(&typed, ENTRY).unwrap();
    let bindings = session::pulse_bindings(&w, ENTRY).unwrap();
    for target in [
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
    ] {
        let bytes = session::executable_object(&w, ENTRY, &bindings, Some(target), true).unwrap();
        let typed_bytes =
            session::executable_object(&typed, ENTRY, &typed_bindings, Some(target), true).unwrap();
        let typed_obj = object::File::parse(typed_bytes.as_slice()).unwrap();
        assert!(typed_obj.symbols().any(|sym| sym.is_undefined()
            && sym.name().is_ok_and(
                |s| s.trim_start_matches('_') == vesper_fiber_abi::abi::TYPED_RUN_SYMBOL
            )));
        let obj = object::File::parse(bytes.as_slice()).unwrap();
        for (name, undefined) in [
            (ENTRY, false),
            ("vesper_fiber_park", true),
            (vesper_fiber_abi::abi::SESSION_RUN_SYMBOL, true),
        ] {
            assert!(
                obj.symbols().any(|sym| sym
                    .name()
                    .is_ok_and(|s| s.trim_start_matches('_') == name)
                    && sym.is_undefined() == undefined),
                "{target}: {name}"
            );
        }
    }
    assert!(matches!(
        session::executable_object(&w, ENTRY, &bindings, Some("wasm32-wasip2"), true),
        Err(BuildError::UnsupportedTarget(_))
    ));
    let missing = Path::new("absent-pulse-archive");
    let cross = session::ExecutableOptions {
        target: Some("riscv64gc-unknown-linux-gnu"),
        ..Default::default()
    };
    assert!(matches!(
        session::build_executable(&w, ENTRY, &bindings, missing, missing, cross),
        Err(BuildError::UnsupportedTarget(_))
    ));
    assert!(matches!(
        session::build_executable(&w, ENTRY, &bindings, missing, missing, Default::default()),
        Err(BuildError::MissingRuntime(_))
    ));
}

#[test]
fn standalone_outputs_reject_text_headers_at_every_depth() {
    const DECLARATIONS: &str = r#"
        copy enum Tick { Ticked, TickFailed(u32), TickCancelled }
        linear effect Pulse { fn pause() -> Tick; }
        struct Details { message: String }
        enum Response { Empty, WithDetails(Details) }
    "#;
    // The descriptor covers all variants and declared failures, even if the
    // particular execution would never take the text-bearing branch.
    for entry in [
        "fn main() -> String eff [Pulse] { Pulse::pause(); String::with_capacity(4) }",
        "fn main() -> Response eff [Pulse] { Pulse::pause(); Empty }",
        "fn main() -> u64 eff [Pulse, Fail[Details]] { Pulse::pause(); 0 }",
    ] {
        let w = world(&format!("{DECLARATIONS}\n{entry}"));
        let bindings = session::pulse_bindings(&w, ENTRY).unwrap();
        let error = session::executable_object(&w, ENTRY, &bindings, None, true).unwrap_err();
        assert!(
            matches!(&error, BuildError::Codegen(message) if message.contains("text output String")),
            "{entry}: {error}"
        );
    }
}

fn runtime() -> &'static Path {
    static RUNTIME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(build_runtime)
}

fn build_runtime() -> PathBuf {
    let runtime = session::runtime_path().unwrap();
    if std::env::var_os(RUNTIME_ENV).is_some() {
        return runtime;
    }
    let archive = runtime.file_name().unwrap();
    if let Some(dir) = std::env::var_os(RUNTIME_RUNFILES_DIR) {
        return PathBuf::from(dir).join(archive);
    }
    // This archive is not in the compiler dependency graph (it uses the
    // compiler to build the Vesper drivers). Build it with the tested CLI.
    let mut build = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    build
        .args(["build", "--locked", "-p", "vesper-pulse-rt"])
        .env("VESPER_PORT_COMPILER", COMPILER);
    let profile = Path::new(COMPILER).parent().unwrap();
    if profile.ends_with("release") {
        build.arg("--release");
    }
    assert!(build.status().unwrap().success());
    profile.join(archive)
}

#[test]
fn two_reads_and_a_yield_run_in_a_standalone_process() {
    let dir = std::env::temp_dir().join(format!("vesper-session-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let src = dir.join("session.ves");
    let exe = dir.join("session.exe");
    fs::write(&src, SOURCE).unwrap();
    let arm = dir.join("arm.o");
    let emitted = Command::new(COMPILER)
        .args([
            "emit",
            "--emit",
            "object",
            "--target",
            "aarch64-unknown-linux-gnu",
        ])
        .arg(&src)
        .arg("-o")
        .arg(&arm)
        .output()
        .unwrap();
    assert!(emitted.status.success(), "{emitted:?}");
    let object = fs::read(&arm).unwrap();
    assert_eq!(
        object::Object::architecture(&object::File::parse(object.as_slice()).unwrap()),
        object::Architecture::Aarch64
    );
    // A well-formed empty archive provides no runtime imports. Keep the
    // linker's symbol diagnostic distinct from a missing archive or codegen.
    let empty = dir.join("empty.lib");
    fs::write(&empty, b"!<arch>\n").unwrap();
    let w = world(SOURCE);
    let bindings = session::pulse_bindings(&w, ENTRY).unwrap();
    let error = session::build_executable(&w, ENTRY, &bindings, &empty, &exe, Default::default())
        .unwrap_err();
    assert!(
        matches!(
            error,
            BuildError::MissingRuntimeSymbol {
                symbol: vesper_fiber_abi::abi::SESSION_RUN_SYMBOL,
                ..
            }
        ) || (cfg!(windows) && matches!(error, BuildError::Link(_))),
        "{error}"
    );
    let runtime = runtime();
    let build = Command::new(COMPILER)
        .arg("build")
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .env(RUNTIME_ENV, runtime)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let mut data = 7u64.to_le_bytes().to_vec();
    data.extend_from_slice(&19u64.to_le_bytes());
    let expected = 42;
    {
        use vesper_fiber_abi::pulse::NativeRuntime;
        let jit = session::NativeSession::compile(&w, ENTRY, &bindings).unwrap();
        let path = dir.join("input");
        fs::write(&path, &data).unwrap();
        let mut rt = NativeRuntime::new(vesper_pulse::select::open_from_env(8).unwrap().0);
        jit.spawn(&mut rt, Some(fs::File::open(path).unwrap()))
            .unwrap();
        let drained = rt.drain(32, true).unwrap();
        assert_eq!(drained.records[0].parks, 3);
        assert_eq!(drained.completed[0].result, expected as u64);
    }
    let mut child = Command::new(&exe).stdin(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(&data).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(expected));
    let failed = Command::new(&exe)
        .env("VESPER_PULSE_DRIVER", "no-such-driver")
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("unknown pulse driver"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn explicitly_bound_read_propagates_an_unhandled_failure() {
    use session::{Cancellation, EffectBinding, ExecutableOptions, Operation, OperationBinding};
    let w = world(include_str!("../examples/native-pulse/typed_failures.ves"));
    let bindings = [EffectBinding {
        effect: "Source".into(),
        ops: vec![OperationBinding::new(
            "read",
            Operation::Read,
            "Got",
            "IoFailed",
            Cancellation::ErrorCode(session::ECANCELED),
        )],
    }];
    assert_eq!(session::pulse_bindings(&w, ENTRY).unwrap(), bindings);
    let dir = std::env::temp_dir().join(format!("vesper-source-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let exe = dir.join("source.exe");
    let input = dir.join("input");
    session::build_executable(
        &w,
        ENTRY,
        &bindings,
        runtime(),
        &exe,
        ExecutableOptions {
            optimize: false,
            ..Default::default()
        },
    )
    .unwrap();
    let jit = session::NativeSession::compile_with_options(&w, ENTRY, &bindings, false).unwrap();
    let jit_result = || {
        let mut rt = vesper_fiber_abi::pulse::NativeRuntime::new(
            vesper_pulse::select::open_from_env(8).unwrap().0,
        );
        jit.spawn(&mut rt, Some(fs::File::open(&input).unwrap()))
            .unwrap();
        let drained = rt.drain(32, true).unwrap();
        jit.decode_completed(&w, &drained.completed[0]).unwrap()
    };
    let run = |word: u64| {
        fs::write(&input, word.to_le_bytes()).unwrap();
        Command::new(&exe)
            .stdin(fs::File::open(&input).unwrap())
            .output()
            .unwrap()
    };
    // The checked fixture doubles the word and divides by the byte count.
    let success = run(168);
    assert_eq!(success.status.code(), Some(42), "{success:?}");
    assert!(matches!(jit_result(), session::SessionResult::Returned(_)));
    let overflow = run(u64::MAX);
    let session::SessionResult::Failed { instance, .. } = jit_result() else {
        panic!("JIT should raise overflow");
    };
    assert_eq!(jit.plan().failures()[instance].name(), "ArithOverflow");
    assert_eq!(overflow.status.code(), Some(1), "{overflow:?}");
    assert!(
        String::from_utf8_lossy(&overflow.stderr).contains("Fail[ArithOverflow]"),
        "{overflow:?}"
    );
    fs::write(&input, []).unwrap();
    let empty = Command::new(&exe)
        .stdin(fs::File::open(&input).unwrap())
        .output()
        .unwrap();
    let session::SessionResult::Failed { instance, .. } = jit_result() else {
        panic!("JIT should raise division by zero");
    };
    assert_eq!(jit.plan().failures()[instance].name(), "RuntimeError");
    let diagnostic = String::from_utf8_lossy(&empty.stderr);
    assert_eq!(empty.status.code(), Some(1));
    assert!(
        diagnostic.contains("Fail[RuntimeError]") && diagnostic.contains("DivisionByZero"),
        "{diagnostic}"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nested_aggregate_uses_only_the_active_result_fields() {
    let source = include_str!("../examples/native-pulse/ticket_tally.ves");
    let dir = std::env::temp_dir().join(format!("vesper-tally-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let exe = dir.join("tally.exe");
    let src = dir.join("tally.ves");
    let input = dir.join("input");
    fs::write(&src, source).unwrap();
    fs::write(
        &input,
        [40u64, 2, 500, 7].map(u64::to_le_bytes).as_flattened(),
    )
    .unwrap();
    let build = Command::new(COMPILER)
        .arg("build")
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .env(RUNTIME_ENV, runtime())
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let run = Command::new(&exe)
        .stdin(fs::File::open(&input).unwrap())
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    let result: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(
        result,
        serde_json::json!({
            "ticket":207, "paused":1, "tally":{"reads":2,"bytes":32,"sum":549,"cancelled":0,"failed":0},
            "last":{"lo":500,"hi":7}
        })
    );
    {
        let w = world(source);
        let bindings = session::pulse_bindings(&w, ENTRY).unwrap();
        let jit = session::NativeSession::compile(&w, ENTRY, &bindings).unwrap();
        let mut rt = vesper_fiber_abi::pulse::NativeRuntime::new(
            vesper_pulse::select::open_from_env(8).unwrap().0,
        );
        jit.spawn(&mut rt, Some(fs::File::open(input).unwrap()))
            .unwrap();
        let drained = rt.drain(32, true).unwrap();
        let completed = &drained.completed[0];
        let tally = &result["tally"];
        let words = [
            &result["ticket"],
            &result["paused"],
            &tally["reads"],
            &tally["bytes"],
            &tally["sum"],
            &tally["cancelled"],
            &tally["failed"],
            &result["last"]["lo"],
            &result["last"]["hi"],
        ];
        for (i, v) in words.iter().enumerate() {
            assert_eq!(v.as_u64(), Some(completed.word(i)));
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
