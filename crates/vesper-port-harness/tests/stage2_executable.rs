//! Stage 2's native executable builder, qualified against the reference
//! compiler: `stage2_builds_the_rust_free_vesper` builds `packages/vesper-cli`
//! natively through `vesper-exe-builder.wasm` under the pinned wasmtime CLI
//! (the phased path `//:vesper_shipped_stage2` uses) and publishes the SH7
//! candidate; `stage2_cross_target_vsys_builds_match_rust` compares `.vsys`
//! library builds for the targets the host cannot link; the other tests
//! check the builder's checkpoint walk and continuation fission. The
//! command-line behaviour of the built `vesper` is replayed by
//! `tests/cli/stage2-exe-*` and `tests/cli/windows-unwind`.
//!
//! Inputs: [`stage2::EXE_BUILDER_ENV`] (the composed component, from
//! `//:vesper-exe-builder.wasm`), the wasmtime CLI ([`stage2::wasmtime`])
//! and [`vesper_port_harness::COMPILER_ENV`] (the reference compiler). Bazel
//! passes all three. Without the builder or the compiler, the test says so
//! and passes outside Bazel and SH7 qualification.
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_port_harness::stage2::backend::Backend;
use vesper_port_harness::stage2::link_record::{
    ARGUMENT_SEPARATOR, COMPILE_FLAG, COMPILES_FILE, LINK_ARGS_FILE, LINK_OBJECT_FILE, OUTPUT_FLAG,
    RECORD_DIR_ENV,
};
use vesper_port_harness::stage2::{self, ExeLinkInput, elf_compare};

#[path = "stage2_executable/cross_runner.rs"]
mod cross_runner;
#[path = "stage2_executable/foreign_object.rs"]
mod foreign_object;

/// The target both compilers build for (an explicit triple with no extra
/// CPU features, so objects do not depend on the machine).
const TRIPLE: &str = "x86_64-unknown-linux-gnu";
// Stage 2 specializes this scalar handler before native emission. Qualify
// its linked result against the reference compiler's general handler lowering.
/// `vesper build`'s linker on this target.
const LINKER: &str = "cc";
/// Why @vesper/exe-builder declines the object (`OBJECT_*`).
const OBJECT_DECLINES: &[&str] = &[
    "",
    "Stage 2's front end made no calls input",
    "native-lib answered with an error",
    "(no exe-builder reason)",
    "native-lib ran out of Stage 2's memory",
    "the program needs capability verifiers",
    "the program has foreign operations",
    "a phase parked its result (the next phase did not run)",
];

/// The fixture packages, from the crate directory.
const FIXTURES_FROM_CRATE: &str = "../../tests/fixtures/stage2_executable";

/// The crate directory: where Cargo runs the tests, or the package's runfiles
/// directory under Bazel. Paths such as `../../packages` start here.
fn crate_dir() -> PathBuf {
    for base in [
        Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf(),
        PathBuf::from("."),
    ] {
        if base.join(FIXTURES_FROM_CRATE).is_dir() {
            return std::fs::canonicalize(base).unwrap();
        }
    }
    panic!("no {FIXTURES_FROM_CRATE} beside the test")
}

fn fixtures() -> PathBuf {
    std::fs::canonicalize(crate_dir().join(FIXTURES_FROM_CRATE)).unwrap()
}

fn bazel() -> bool {
    std::env::var_os("TEST_SRCDIR").is_some()
}

/// A path from the environment, absolute (Bazel gives runfiles paths).
fn env_path(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os(name).filter(|v| !v.is_empty())?);
    Some(std::fs::canonicalize(&path).unwrap_or(path))
}

/// A missing input must fail qualification even when Cargo runs outside Bazel.
fn qualification_inputs() -> Option<(PathBuf, PathBuf)> {
    component_and_reference(stage2::EXE_BUILDER_ENV)
}

fn component_and_reference(component: &str) -> Option<(PathBuf, PathBuf)> {
    let backend = Backend::from_environment().unwrap();
    let builder = env_path(component);
    let compiler = env_path(vesper_port_harness::COMPILER_ENV);
    if let (Some(builder), Some(compiler)) = (builder, compiler) {
        if backend == Backend::Sh7 {
            backend.verify_builder(&builder).unwrap();
            assert!(
                compiler.is_file(),
                "missing reference compiler {compiler:?}"
            );
            assert_ne!(compiler, builder, "the reference must be independent");
        }
        return Some((builder, compiler));
    }
    assert!(
        !bazel() && backend != Backend::Sh7,
        "{} and {} must be set for qualification",
        component,
        vesper_port_harness::COMPILER_ENV
    );
    eprintln!(
        "skipped: set {} and {}",
        component,
        vesper_port_harness::COMPILER_ENV
    );
    None
}

fn run(command: &mut Command) -> Result<std::process::Output, String> {
    command.env("VESPER_BUILD_UI", "simple");
    command.output().map_err(|e| format!("{command:?}: {e}"))
}

fn checked(command: &mut Command) -> Result<(), String> {
    let out = run(command)?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!(
        "{command:?} failed ({}):\n{}{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    ))
}

/// The exit status and standard output of `exe`.
fn outcome(exe: &Path) -> Result<(Option<i32>, Vec<u8>), String> {
    let out = run(&mut Command::new(exe))?;
    Ok((out.status.code(), out.stdout))
}

/// An optimized checkpoint with one interned name and empty program and calls
/// sections. Names in this fixture are word-aligned.
fn checkpoint_with_name(name: &[u8]) -> Vec<u8> {
    const EMPTY_SECTION_WORDS: usize = 64;
    let mut wire = Vec::new();
    for word in [0, 1, 1, name.len() as u64] {
        wire.extend(word.to_le_bytes());
    }
    wire.extend(name);
    wire.extend([0; EMPTY_SECTION_WORDS * size_of::<u64>()]);
    wire
}

#[test]
fn inline_checkpoint_preserves_words_across_chunk_boundaries() {
    let backend = Backend::from_environment().unwrap();
    let Some(builder) = env_path(stage2::EXE_BUILDER_ENV) else {
        assert!(
            !bazel() && backend != Backend::Sh7,
            "{} is required for qualification",
            stage2::EXE_BUILDER_ENV
        );
        eprintln!(
            "skipped: set {} to the composed executable builder",
            stage2::EXE_BUILDER_ENV
        );
        return;
    };
    backend.verify_builder(&builder).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("probe.o.walk");
    let words_path = scratch.path().join("probe.o.words");
    let pending = scratch.path().join("probe.o.walk.pending");
    std::fs::write(&words_path, []).unwrap();
    let apply = |input: &[u8], status: &str| {
        std::fs::write(&path, input).unwrap();
        checked(
            stage2::builder_command(&stage2::builder_host().unwrap(), backend)
                .unwrap()
                .arg("--dir")
                .arg(format!("{}::.", scratch.path().display()))
                .args(["--argv0", "exe-builder"])
                .arg(&builder)
                .args(["fixture", TRIPLE, "probe.o", "status", "inline-apply"]),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(scratch.path().join("status"))
                .unwrap()
                .trim(),
            status
        );
        assert!(!pending.exists());
        std::fs::read(&path).unwrap()
    };
    // The encoder also interns built-in type names. Preserve that small
    // canonical output, changing only this variable-length name and its length.
    const MARKER: &[u8; 8] = b"markword";
    const PARKED: &str = "object 7";
    let small = apply(&checkpoint_with_name(MARKER), PARKED);
    let start = small
        .windows(MARKER.len())
        .position(|bytes| bytes == MARKER)
        .unwrap();
    const NAME_BYTES: usize = 2 * 1024 * 1024;
    let large: Vec<_> = b"checkpoint-word-payload"
        .iter()
        .copied()
        .cycle()
        .take(NAME_BYTES)
        .collect();
    let mut expected = small[..start - size_of::<u64>()].to_vec();
    expected.extend((large.len() as u64).to_le_bytes());
    expected.extend(&large);
    expected.extend(&small[start + MARKER.len()..]);
    assert!(
        apply(&checkpoint_with_name(&large), PARKED) == expected,
        "multichunk walk differed"
    );
    assert_eq!(apply(MARKER, "object 2\nmalformed walk file"), MARKER);
    // A missing input must preserve the last checkpoint and discard any
    // incomplete write left by an interrupted attempt.
    std::fs::remove_file(words_path).unwrap();
    std::fs::write(&pending, MARKER).unwrap();
    assert_eq!(apply(&small, "object 4"), small);
}

/// Targets `.vsys` libraries support (`VSYS_TARGETS`), built with the
/// recording linker instead of the host's, which cannot link the others:
/// the Linux x86-64 host's own (so the fixtures also compare there) and the
/// targets that are not the host's, with the fixtures built for each. riscv64
/// has the fixtures that need no per-target `std` descriptor (none exist for
/// it: the reference refuses `vsys_argc` and `vsys_stdout` there too).
const CROSS_TARGETS: &[(&str, &[&str])] = &[
    (TRIPLE, ALL_FOREIGN_FIXTURES),
    (foreign_object::ARM_LINUX, ALL_FOREIGN_FIXTURES),
    ("aarch64-apple-darwin", ALL_FOREIGN_FIXTURES),
    (foreign_object::RISCV_LINUX, RISCV64_FIXTURES),
];
/// The `.vsys` fixtures that do not import `std`'s fs or env.
const RISCV64_FIXTURES: &[&str] = &[
    "vsys_blake3",
    "vsys_wide_result",
    "vsys_cstr_list",
    "vsys_cwstr",
    "vsys_pinned",
    "vsys_wire_enum",
];
/// Every `.vsys` fixture, by name.
const ALL_FOREIGN_FIXTURES: &[&str] = &[
    "vsys_argc",
    "vsys_blake3",
    "vsys_wide_result",
    "vsys_cstr_list",
    "vsys_cwstr",
    "vsys_pinned",
    "vsys_wire_enum",
    "vsys_stdout",
];
/// The linker that records its inputs (src/bin/vesper-link-record.rs).
const RECORDING_LINKER: &str = env!("CARGO_BIN_EXE_vesper-link-record");
/// The linker's closing library and the output flag.
const LINK_MATH: &str = "-lm";
/// The extension of a package object that needs no compiling.
const PREBUILT_EXTENSION: &str = "o";

/// The file names of the sources `vesper build` compiled, in order.
fn recorded_compiles(record: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(record.join(COMPILES_FILE)).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let args: Vec<&str> = line.split(ARGUMENT_SEPARATOR).collect();
            let source = args.get(args.iter().position(|a| *a == COMPILE_FLAG)? + 1)?;
            Some(file_name(Path::new(source)))
        })
        .collect()
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

/// Compare the two compilers' objects, package sources and linker arguments.
/// SH7 compares the objects' link interfaces on foreign targets. The host
/// fixtures are replayed by `tests/cli/stage2-exe-3`.
fn compare_cross(
    builder: &Path,
    wasmtime: &Path,
    compiler: &Path,
    (name, triple): (&str, &str),
    scratch: &Path,
    runner: Option<&cross_runner::Tools>,
) -> Result<(), String> {
    let package = fixtures().join(name);
    let dir = scratch.join(format!("{name}-{triple}"));
    let record = dir.join("record");
    std::fs::create_dir_all(&record).map_err(|e| format!("{}: {e}", record.display()))?;
    let object = dir.join("stage2.o");
    let built = stage2::build_executable(&stage2::ExeRequest {
        builder,
        wasmtime,
        package: &package,
        target: triple,
        object: &object,
        scratch: &dir.join("scratch"),
    })?;
    if built.object != 0 {
        let why = OBJECT_DECLINES
            .get(built.object as usize)
            .copied()
            .unwrap_or("an unknown reason");
        return Err(format!("declined ({why}): {}", built.error.trim_end()));
    }
    checked(
        Command::new(compiler)
            .env(RECORD_DIR_ENV, &record)
            .args(["build", "--target", triple, "--linker", RECORDING_LINKER])
            .arg(&package)
            .arg(OUTPUT_FLAG)
            .arg(dir.join("rust")),
    )?;
    let ours = std::fs::read(&object).map_err(|e| format!("{}: {e}", object.display()))?;
    let theirs = std::fs::read(record.join(LINK_OBJECT_FILE)).map_err(|e| format!("{e}"))?;
    // An ELF executable's functions each get a section from the reference
    // compiler (`function_sections`) and share one `.text` in Stage 2's.
    if Backend::from_environment()? == Backend::Sh7 {
        foreign_object::compare(triple, &ours, &theirs)?;
    } else if ours != theirs {
        elf_compare::same_code(&ours, &theirs).map_err(|e| {
            format!(
                "objects differ ({} bytes from Stage 2, {} from Rust): {e}",
                ours.len(),
                theirs.len()
            )
        })?;
    }
    let sources: Vec<String> = built
        .link
        .iter()
        .filter_map(|input| match input {
            ExeLinkInput::Object(file)
                if file.extension().and_then(|e| e.to_str()) != Some(PREBUILT_EXTENSION) =>
            {
                Some(file_name(file))
            }
            _ => None,
        })
        .collect();
    if sources != recorded_compiles(&record) {
        return Err(format!(
            "package objects compiled differ: Stage 2 {sources:?}, Rust {:?}",
            recorded_compiles(&record)
        ));
    }
    // After the object and the package objects: `-o <exe>`, then the
    // libraries, `-lpthread -ldl` and `-lm`.
    let recorded =
        std::fs::read_to_string(record.join(LINK_ARGS_FILE)).map_err(|e| e.to_string())?;
    let args: Vec<&str> = recorded.lines().collect();
    let output_at = args.iter().position(|a| *a == OUTPUT_FLAG).ok_or("no -o")?;
    let objects = built
        .link
        .iter()
        .filter(|input| matches!(input, ExeLinkInput::Object(_)))
        .count();
    if output_at != 1 + objects {
        return Err(format!(
            "Rust links {} package objects, Stage 2 plans {objects}",
            output_at - 1
        ));
    }
    let mut expected = Command::new(RECORDING_LINKER);
    stage2::unix_libraries(&mut expected, &built.link, &[], cfg!(target_os = "macos"));
    let mut expected: Vec<String> = expected
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    expected.push(LINK_MATH.to_owned());
    let actual: Vec<String> = args[output_at + 2..]
        .iter()
        .map(|a| (*a).to_owned())
        .collect();
    if actual != expected {
        return Err(format!(
            "link arguments differ: Stage 2 {expected:?}, Rust {actual:?}"
        ));
    }
    if let Some(tools) = runner {
        tools.compare(&dir, &object, &record.join(LINK_OBJECT_FILE), &built.link)?;
    }
    Ok(())
}

#[test]
fn stage2_cross_target_vsys_builds_match_rust() {
    let Some((builder, compiler)) = qualification_inputs() else {
        return;
    };
    let wasmtime = stage2::builder_host().unwrap();
    let runners = cross_runner::configured().expect("cross-target execution tools");
    let scratch =
        std::env::temp_dir().join(format!("vesper-stage2-cross-vsys-{}", std::process::id()));
    let mut failures = Vec::new();
    let mut builds = 0;
    for &(triple, names) in CROSS_TARGETS {
        for &name in names {
            builds += 1;
            match compare_cross(
                &builder,
                &wasmtime,
                &compiler,
                (name, triple),
                &scratch,
                runners.get(triple),
            ) {
                Ok(()) => eprintln!("{name} for {triple}: matched"),
                Err(e) => failures.push(format!("{name} for {triple}: {e}")),
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    assert!(
        failures.is_empty(),
        "{} of {} builds differ:\n{}",
        failures.len(),
        builds,
        failures.join("\n")
    );
    assert!(builds > 0, "no cross-target builds compared");
    println!("flip-gate differential differences=0 cases={builds}");
}

/// The Stage 2 `vesper` (packages/vesper-cli), relative to this crate.
/// The repository's examples, from the crate directory.
const EXAMPLES: &str = "../../examples";
const CLI_PACKAGE: &str = "../../packages/vesper-cli";
const SH7_CLI_PACKAGE: &str = "../../target/sh7/packages/vesper-cli";
const SH7_CLI_OUTPUT: &str = "../../target/flip-gate/vesper-sh7";
const EXPORT_SH7: &str = "VESPER_SH7_EXPORT_CLI";
/// The arguments both `vesper`s must answer byte for byte.
const CLI_ANSWERS: &[&[&str]] = &[&[], &["--help"], &["-h"], &["--version"], &["-V"]];

/// The least script cases that the Stage 2 `vesper` must answer (not decline).
#[test]
fn stage2_builds_the_rust_free_vesper() {
    let Some((builder, compiler)) = qualification_inputs() else {
        return;
    };
    let wasmtime = stage2::builder_host().unwrap();
    let sh7 = Backend::from_environment().unwrap() == Backend::Sh7;
    let root = crate_dir();
    let package = root.join(if sh7 { SH7_CLI_PACKAGE } else { CLI_PACKAGE });
    let package = std::fs::canonicalize(&package)
        .unwrap_or_else(|e| panic!("cannot find CLI sources {}: {e}", package.display()));
    let scratch_dir = tempfile::Builder::new()
        .prefix("vesper-stage2-cli-")
        .tempdir()
        .unwrap();
    let scratch = scratch_dir.path();
    // On this compiler-sized graph, a Windows-specific function set fills
    // the checker's retained-row slab during trait planning. A bad rollover
    // would corrupt an earlier generic caller and trap before parking.
    let windows = scratch.join("windows-request");
    let windows_object = windows.join("vesper.o");
    let parked = stage2::park_executable_request(&stage2::ExeRequest {
        builder: &builder,
        wasmtime: &wasmtime,
        package: &package,
        target: "x86_64-pc-windows-msvc",
        object: &windows_object,
        scratch: &windows,
    })
    .expect("park the Windows CLI request");
    assert_eq!(parked.object, stage2::EXE_OBJECT_PARKED, "{}", parked.error);
    assert!(std::fs::metadata(&windows_object).unwrap().len() > 0);
    // Release the large request before running the Linux object phases below.
    std::fs::remove_dir_all(windows).unwrap();
    let exe = scratch.join("vesper");
    stage2::build_shipped(&builder, &wasmtime, &package, TRIPLE, &exe, scratch)
        .unwrap_or_else(|e| panic!("the Rust-free vesper build failed: {e}"));
    for args in CLI_ANSWERS {
        let ours = run(Command::new(&exe).args(*args)).unwrap();
        let theirs = run(Command::new(&compiler).args(*args)).unwrap();
        assert_eq!(
            (ours.status.code(), &ours.stdout, &ours.stderr),
            (theirs.status.code(), &theirs.stdout, &theirs.stderr),
            "vesper {args:?} answers differently"
        );
    }
    let hello = fixtures().join("hello");
    for command in ["check", "run", "jit"] {
        let ours = run(Command::new(&exe).arg(command).arg(&hello)).unwrap();
        let theirs = run(Command::new(&compiler).arg(command).arg(&hello)).unwrap();
        assert!(
            theirs.status.success(),
            "reference {command} failed: {theirs:?}"
        );
        assert_eq!(
            (ours.status.code(), &ours.stdout, &ours.stderr),
            (theirs.status.code(), &theirs.stdout, &theirs.stderr),
            "vesper {command} answers differently for the hello package"
        );
    }
    // Publish only after all behavioral comparisons pass. The port ABI
    // tests must exercise this exact executable as well as the reference.
    if sh7 && std::env::var_os(EXPORT_SH7).is_some() {
        let output = root.join(SH7_CLI_OUTPUT);
        let staged = output.with_extension("pending");
        std::fs::copy(&exe, &staged).unwrap();
        std::fs::rename(staged, output).unwrap();
    }
    println!("flip-gate differential differences=0 cases=1");
}

/// The Stage 2 `vesper` built for wasm32-wasip2. SH7 requires the raw
/// component without Cranelift, independently of the native CLI.
const STAGE2_CLI_ENV: &str = "VESPER_STAGE2_CLI";
/// Where the scratch directory is preopened in the guest.
const GUEST_ROOT: &str = "/w";

/// Where the Stage 2 `vesper` writes the package of a single source file
/// (its `TMPDIR`), under the scratch directory, since only that is preopened.
const GUEST_TEMP: &str = "tmp";
/// What the Stage 2 `vesper build` says under WASI, which starts no
/// process: the object is written, and the link is the host's. The
/// wasmtime CLI exits 0 whatever `main` returns (`wasi:cli/run` carries no
/// exit code from Stage 2's components), so only the output is compared.
const NO_LINKER: &str = "vesper: could not invoke native linker 'cc': ";
/// `vesper build`'s object beside the executable (`with_extension`).
const OBJECT_EXTENSION: &str = "vesper.o";

/// `vesper <args>` from the Stage 2 `vesper` under wasmtime, with
/// `scratch` preopened as [`GUEST_ROOT`].
fn stage2_cli(
    wasmtime: &Path,
    cli: &Path,
    scratch: &Path,
    args: &[&str],
) -> Result<std::process::Output, String> {
    run(Command::new(wasmtime)
        .arg("run")
        .arg("--dir")
        .arg(format!("{}::{GUEST_ROOT}", scratch.display()))
        .arg("--env")
        .arg(format!("TMPDIR={GUEST_ROOT}/{GUEST_TEMP}"))
        .args(["--env", "VESPER_BUILD_UI=simple"])
        .args(["--argv0", "vesper"])
        .arg(cli)
        .args(args))
}

/// The fission pass has two independent lowering implementations. Compare
/// the diagnostics, evaluator result and linked behavior of both exits.
#[test]
fn continuation_fission_matches_reference() {
    let Some((cli, compiler)) =
        env_path(STAGE2_CLI_ENV).zip(env_path(vesper_port_harness::COMPILER_ENV))
    else {
        assert!(!bazel(), "missing Stage 2 CLI or reference compiler");
        eprintln!("skipped: set {STAGE2_CLI_ENV} and the reference compiler");
        return;
    };
    let wasmtime = stage2::wasmtime();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join(GUEST_TEMP)).unwrap();
    let input = root.join("fission.ves");
    let guest = format!("{GUEST_ROOT}/fission.ves");
    let source =
        std::fs::read_to_string(crate_dir().join(EXAMPLES).join("continuation_fission.ves"))
            .unwrap();
    let batch = std::fs::read_to_string(
        crate_dir()
            .join(EXAMPLES)
            .join("continuation_fission_batch.ves"),
    )
    .unwrap();
    let stateful = batch
        .replace(
            "handle Checkpoint in {",
            "handle Checkpoint state counter = 0u64 in {",
        )
        .replace(
            "return value => value",
            "return (value, counter) => value +% counter",
        )
        .replace("poll(abort, k)", "poll(abort, counter, k)")
        .replace("k.resume(35u64)", "k.resume(33u64, counter +% 1u64)");
    let forwarded = r#"
        effect Stop { fn stop() -> u64; }
        linear struct Tx {
            id: u64,
            reap(sink self) { let Tx { id } = self; }
        }
        fn work() -> u64 eff [Stop] {
            let tx = Tx { id: 8 };
            let answer = Stop::stop();
            let Tx { id } = tx;
            answer
        }
        fn relay() -> u64 eff [Stop] { work() }
        fn main() -> u64 {
            handle Stop in { relay() } with {
                return x => x,
                stop(k) => { k.reap(); 42u64 },
            }
        }
    "#;
    for (label, fixture) in [
        (
            "frozen",
            source.replace("let value =", "let read = page; let value ="),
        ),
        (
            "shadow",
            source.replace("let value =", "let page = 9u64; let value ="),
        ),
        (
            "grade",
            source.replace("EscrowMem @<= 8", "EscrowMem @<= 7"),
        ),
        (
            "parameter",
            source.replace(" = self;", " = self; let read = page;"),
        ),
        (
            "repeated projection",
            source.replace("k.reap();", "k.reap(); k.reap();"),
        ),
        ("partial projection", source.replace("k.reap();", "")),
        (
            "claim",
            source.replace(
                "claim(sink ticket, escrow page)",
                "claim(sink ticket, escrow value)",
            ),
        ),
        (
            "unmarked",
            source.replace("submit(escrow page)", "submit(page)"),
        ),
        ("forwarded linearity", forwarded.replace("k.reap();", "")),
        ("sink without its loan", source.replace("fn example(",
            "fn end(sink t: Ticket) -> u64 { let Ticket { id } = t; id } fn example(")
            .replace("claim(sink ticket, escrow page) +%", "end(sink ticket) +%")),
        ("ordinary sinks", String::from(r#"
            linear struct Tx { id: u64, reap(sink self) { let Tx { id } = self; } }
            fn end(sink a: Tx, sink b: Tx) -> u64 {
                let Tx { id } = a;
                let Tx { id: j } = b;
                id +% j
            }
            fn main() -> u64 {
                let a = Tx { id: 12 };
                let b = Tx { id: 30 };
                end(sink a, sink b)
            }
        "#)),
        (
            "unconsumed in suffix",
            forwarded.replace("let Tx { id } = tx;", ""),
        ),
        (
            "ill-typed suffix",
            forwarded.replace(
                "let Tx { id } = tx;",
                "let Tx { id } = tx; let n: u64 = false;",
            ),
        ),
        (
            "continuation escape",
            forwarded.replace("k.reap();", "let f = k; k.reap();"),
        ),
        (
            "shadowed continuation",
            forwarded.replace("k.reap();", "let k = 0u64; k.reap();"),
        ),
        (
            "empty slice",
            String::from(
                r#"
            effect Stop { fn stop() -> u64; }
            fn main() -> u64 {
                handle Stop in {
                    let value = Stop::stop();
                    value
                } with {
                    return x => x,
                    stop(k) => { k.reap(); 42u64 },
                }
            }
        "#,
            ),
        ),
        (
            "projection match",
            forwarded.replace(
                "{ k.reap(); 42u64 }",
                "match true { true => { k.reap(); 42u64 }, false => k.resume(0u64), }",
            ),
        ),
        (
            "moved ticket",
            source.replace("let value =", "let Ticket { id } = ticket; let value ="),
        ),
        (
            "reaper type",
            source.replace("self, escrow page: u64", "self, escrow page: bool"),
        ),
        (
            "no applicable reaper",
            String::from(
                r#"
            effect Stop { fn stop() -> u64; }
            linear struct Tx { id: u64 }
            fn main() -> u64 {
                handle Stop in {
                    let tx = Tx { id: 1 };
                    let answer = Stop::stop();
                    let Tx { id } = tx;
                    answer
                } with {
                    return x => x,
                    stop(k) => { k.reap(); 0u64 },
                }
            }
        "#,
            ),
        ),
        (
            "escape",
            source
                .replace("let page = 0u64;", "")
                .replace("handle Checkpoint", "let page = 0u64; handle Checkpoint"),
        ),
        ("forwarded reap", forwarded.to_owned()),
        (
            "forwarded resume",
            forwarded.replace("{ k.reap(); 42u64 }", "k.resume(42u64)"),
        ),
        (
            "two tickets",
            source
                .replace(
                    "let value =",
                    "let second = 1u64; let z = submit(escrow second); let value =",
                )
                .replace(
                    "claim(sink ticket, escrow page)",
                    "claim(sink z, escrow second); claim(sink ticket, escrow page)",
                )
                .replace(
                    "IoReap @<= 1, EscrowMem @<= 8",
                    "IoReap @<= 2, EscrowMem @<= 16",
                ),
        ),
        (
            "sequential tickets",
            source.replace(
                "let ticket =",
                "let first = submit(escrow page); Checkpoint::poll(); claim(sink first, escrow page); let ticket =",
            ),
        ),
        (
            "unused operation result",
            source.replace("let value = Checkpoint::poll();", "Checkpoint::poll(); let value = 35u64;"),
        ),
        ("stateful", stateful),
        ("batch", batch),
        ("valid", source),
    ] {
        std::fs::write(&input, &fixture).unwrap();
        let ours = stage2_cli(&wasmtime, &cli, root, &["check", &guest, "--json"]).unwrap();
        let reference = run(Command::new(&compiler)
            .arg("check")
            .arg(&input)
            .arg("--json"))
        .unwrap();
        let valid = matches!(
            label,
            "valid"
                | "forwarded reap"
                | "forwarded resume"
                | "two tickets"
                | "empty slice"
                | "projection match"
                | "ordinary sinks"
                | "sequential tickets"
                | "batch"
                | "stateful"
                | "unused operation result"
        );
        assert_eq!(reference.status.success(), valid, "{label}");
        assert_eq!(ours.status.code(), reference.status.code(), "{label}");
        assert_eq!(
            String::from_utf8_lossy(&ours.stdout),
            String::from_utf8_lossy(&reference.stdout),
            "{label}"
        );
        if valid {
            let ours = stage2_cli(&wasmtime, &cli, root, &["run", &guest]).unwrap();
            let reference = run(Command::new(&compiler).arg("run").arg(&input)).unwrap();
            assert!(
                ours.status.success() && reference.status.success(),
                "{label}"
            );
            assert_eq!(ours.stdout, reference.stdout, "{label}");
        }
        if matches!(label, "valid" | "batch" | "stateful") {
            compare_fission_image(&wasmtime, &cli, &compiler, root, &input, &guest, label);
        }
    }
}

fn compare_fission_image(
    wasmtime: &Path,
    cli: &Path,
    compiler: &Path,
    root: &Path,
    input: &Path,
    guest: &str,
    label: &str,
) {
    let output = format!("{GUEST_ROOT}/{label}");
    let built = stage2_cli(
        wasmtime,
        cli,
        root,
        &["build", guest, "-o", &output, "--target", TRIPLE],
    )
    .unwrap();
    assert!(
        String::from_utf8_lossy(&built.stderr).starts_with(NO_LINKER),
        "{built:?}"
    );
    let exe = root.join(label);
    checked(
        Command::new(LINKER)
            .arg(exe.with_extension(OBJECT_EXTENSION))
            .arg("-o")
            .arg(&exe)
            .arg(LINK_MATH),
    )
    .unwrap();
    let reference = root.join(format!("reference-{label}"));
    checked(
        Command::new(compiler)
            .arg("build")
            .arg(input)
            .arg("-o")
            .arg(&reference),
    )
    .unwrap();
    let expected = outcome(&reference).unwrap();
    assert_eq!(expected.0, Some(42));
    assert_eq!(outcome(&exe).unwrap(), expected);
}
