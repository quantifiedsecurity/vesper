//! The Vesper driver end to end (self-hosting SH5 lane 12, #1335): the
//! hybrid's `main` is `@vesper/hybrid-driver` (modules/driver), which parses
//! the arguments with `@vesper/driver`, runs each compiler pass through the
//! hybrid's Rust and links through `@vesper-std/process`. Here the hybrid
//! and the default compiler run every option set the CLI suites use for
//! `check`, `run`, `jit`, `build` and `emit` over `examples/`, the package
//! fixtures and a few programs written for the build and error paths, and
//! must agree on exit status, stdout, stderr and every file written.
//!
//! The corpus-wide `check`/`emit` differential is tests/differential.rs;
//! the parser's own differential is the root package's
//! tests/self_host_driver.rs.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

fn which(name: &Path) -> Option<PathBuf> {
    let suffixed = format!("{}{}", name.display(), std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| [dir.join(name), dir.join(&suffixed)])
        .find(|p| p.is_file())
        .and_then(|p| p.canonicalize().ok())
}

fn resolve(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        which(&path).unwrap_or(path)
    }
}

fn hybrid() -> PathBuf {
    resolve(PathBuf::from(env!("CARGO_BIN_EXE_vesper-hybrid")))
}

/// The default compiler, as in tests/differential.rs.
fn default_compiler() -> PathBuf {
    for var in ["VESPER_DEFAULT_COMPILER", "VESPER_PORT_COMPILER"] {
        if let Some(path) = std::env::var_os(var) {
            let path = resolve(PathBuf::from(path));
            assert!(path.is_file(), "{var}={} is not a file", path.display());
            return path;
        }
    }
    let hybrid = hybrid();
    let target = hybrid
        .parent()
        .and_then(Path::parent)
        .expect("target directory");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(repository())
        .args(["build", "--locked", "-p", "vesper", "--bin", "vesper"])
        .arg("--target-dir")
        .arg(target)
        .status()
        .expect("run cargo build --bin vesper");
    assert!(status.success(), "cargo build --bin vesper failed");
    target
        .join("debug")
        .join(format!("vesper{}", std::env::consts::EXE_SUFFIX))
}

/// Programs for the paths the corpus does not reach.
const PROGRAMS: &[(&str, &str)] = &[
    ("ok.ves", "fn main() -> i64 {\n    40 + 2\n}\n"),
    ("unit.ves", "fn main() {\n}\n"),
    ("args.ves", "fn main(x: i64) -> i64 {\n    x\n}\n"),
    ("entry.ves", "fn other() -> i64 {\n    7\n}\n"),
    ("syntax.ves", "fn main( -> i64 {\n"),
    ("semantic.ves", "fn main() -> i64 {\n    nope\n}\n"),
    (
        "lib.ves",
        "pub fn add(a: u64, b: u64) -> u64 {\n    wrapping_add(a, b)\n}\n",
    ),
    // Source sugar (#1313): expanded before checking, and diagnostics
    // mapped back through the expansion's source map.
    (
        "sugar.ves",
        "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\nfn main() -> i64 {\n    1 .+ 42\n}\n",
    ),
    (
        "sugar_error.ves",
        "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\nfn main() -> i64 {\n    1 .+ nope\n}\n",
    ),
    // The parts of `check::check` the driver sequences (#1900): untyped
    // value-enum members (rewritten, and with their own diagnostics),
    // `use` outside a package after a rewrite, the Beacon prelude and
    // rules (tests/fixtures/trace_effects), and source tensor types
    // (tests/fixtures/tensor_types).
    (
        "untyped.ves",
        "enum Helper: _ { Trace = 6, Next = 1 << 40 }\nfn wide(x: u64) -> u64 {\n    x\n}\nfn main() -> i64 {\n    Helper::Trace + 1\n}\n",
    ),
    (
        "untyped_error.ves",
        "fn f() -> u64 {\n    3\n}\nenum E: _ { A = f() }\nfn main() -> u64 {\n    E::A + nope\n}\n",
    ),
    (
        "untyped_use.ves",
        "use self::x::y;\nenum E: _ { A = 1 }\nfn main() -> u64 {\n    E::A\n}\n",
    ),
    (
        "beacon.ves",
        "copy struct Secret[T] {\n    value: T,\n}\ncopy struct Login {\n    user_id: u64,\n    password: Secret[u64],\n}\nfn fingerprint(s: Secret[u64]) -> u64 {\n    7\n}\nimpl Telemetrable for Login {\n    fn telemetry_attr(in self) -> TelemetryAttr {\n        TelemetryAttr::Count(fingerprint(self.password))\n    }\n}\nfn main() -> u64 {\n    0\n}\n",
    ),
    (
        "tensor.ves",
        "fn rotate[D: dim](x: Tensor[F32, [1, D * 2]]) -> Tensor[F32, [1, D * 2]] eff [Tensor] {\n    Tensor::rope(x, 3)\n}\nfn f(x: Tensor[F32, [1, 4]]) -> Tensor[F32, [1, 4]] eff [Tensor] {\n    let g = rotate;\n    g(x)\n}\n",
    ),
];

/// Option sets, each run on every input. `{out}` is a fresh output path
/// in the run's directory, `{dir}` a missing directory.
const OPTION_SETS: &[&[&str]] = &[
    &["check"],
    &["check", "--json"],
    &["check", "--include-tests"],
    &["run"],
    &["run", "--no-opt"],
    &["run", "--fuel", "3"],
    &["run", "--entry", "other"],
    &["jit"],
    &["jit", "--no-opt"],
    // One optimizer at a time (#1929; the arithmetic oracle's settings).
    &["run", "--no-ast-opt"],
    &["run", "--no-ir-opt"],
    &["jit", "--no-ast-opt"],
    &["jit", "--no-ir-opt"],
    &["emit", "--emit", "hir", "--no-ast-opt"],
    &["check", "--no-ir-opt"],
    &["emit", "--emit", "hir"],
    &["emit", "--emit", "ir"],
    &["emit", "--emit", "ir", "--no-opt"],
    &["emit", "--emit", "cst"],
    &["emit", "--emit", "lean"],
    &["emit", "--emit", "clif"],
    // Group 3 of #1367 (#1894): the driver writes emitted text itself.
    &["emit", "--emit", "ir", "-o", "{out}"],
    &["emit", "--emit", "ir", "--no-opt", "-o", "{out}"],
    &["emit", "--emit", "lean", "-o", "{out}"],
    &["emit", "--emit", "clif", "-o", "{out}"],
    &["emit", "--emit", "ir", "-o", "{dir}/a.out"],
    &["emit", "--emit", "clif", "-o", "{dir}/a.out"],
    &["run", "--entry", "missing"],
    // Slice 2 of #1894: the driver runs the native verifiers' orchestration
    // (whether they run, the policy file, the report and the verdict).
    &[
        "emit",
        "--emit",
        "clif",
        "--verify-stack",
        "--verify-policy",
        "{policy}",
    ],
    &[
        "emit",
        "--emit",
        "clif",
        "-o",
        "{out}",
        "--verify-stack",
        "--verify-policy",
        "{roomy}",
    ],
    &[
        "emit",
        "--emit",
        "object",
        "-o",
        "{out}",
        "--verify-stack",
        "--verify-policy",
        "{dir}/a.out",
    ],
    &[
        "build",
        "-o",
        "{out}",
        "--verify-stack",
        "--verify-policy",
        "{badpolicy}",
    ],
    &[
        "build",
        "-o",
        "{out}",
        "--verify-stack",
        "--verify-policy",
        "{binpolicy}",
    ],
    &[
        "build",
        "-o",
        "{out}",
        "--verify-stack",
        "--verify-policy",
        "{roomy}",
    ],
    &["emit", "--emit", "clif", "--verify-policy", "{badpolicy}"],
    &["emit", "--emit", "object", "-o", "{out}"],
    &["emit", "--emit", "object"],
    &[
        "emit",
        "--emit",
        "interface",
        "--package",
        "@t/x",
        "-o",
        "{out}",
    ],
    &["emit", "--emit", "interface"],
    &["emit", "--emit", "bogus"],
    &["build", "-o", "{out}"],
    &["build", "-o", "{out}", "--no-opt"],
    &["build", "-o", "{out}", "--entry", "other"],
    &["build", "-o", "{dir}/a.out"],
    &["build", "-o", "{out}", "--linker", "vesper-no-such-linker"],
    &["build", "-o", "{out}", "--codegen", "other"],
    &["build", "-o", "{out}", "--codegen", "verified", "--tee"],
    // The verified build in the Vesper driver (#1895): the host target,
    // a Linux ELF one, a failed write, a target it refuses, and the Mach-O
    // and COFF objects with a linker that does not start.
    &["build", "-o", "{out}", "--codegen", "verified"],
    &[
        "build",
        "-o",
        "{out}",
        "--codegen",
        "verified",
        "--target",
        "aarch64-unknown-linux-gnu",
    ],
    &[
        "build",
        "-o",
        "{dir}/a.out",
        "--codegen",
        "verified",
        "--target",
        "x86_64-unknown-linux-gnu",
    ],
    &[
        "build",
        "-o",
        "{out}",
        "--codegen",
        "verified",
        "--target",
        "x86_64-apple-darwin",
    ],
    &[
        "build",
        "-o",
        "{out}",
        "--codegen",
        "verified",
        "--target",
        "aarch64-apple-darwin",
        "--linker",
        "vesper-no-such-linker",
    ],
    &[
        "build",
        "-o",
        "{out}",
        "--codegen",
        "verified",
        "--target",
        "x86_64-pc-windows-msvc",
        "--linker",
        "vesper-no-such-linker",
    ],
    &[
        "build",
        "-o",
        "{out}",
        "--target",
        "wasm32-wasip2",
        "--verify-stack",
    ],
    // The wasm build in the Vesper driver (#1895).
    &["build", "-o", "{out}", "--target", "wasm32-wasip2"],
    &[
        "build",
        "-o",
        "{out}",
        "--target",
        "wasm32-wasip2",
        "--no-opt",
    ],
    &[
        "build",
        "-o",
        "{out}",
        "--target",
        "wasm32-wasip2",
        "--entry",
        "other",
    ],
    &["emit", "--emit", "object", "--target-features", "sse3"],
    &["build", "--lib", "-o", "{out}"],
    &["build", "--lib"],
    &["build", "--lib-name", "x", "-o", "{out}"],
    &["check", "--lib"],
    &["emit", "--emit", "clif", "--verify-stack"],
    &["build", "-o", "{out}", "--verify=stack,realtime"],
];

#[cfg(unix)]
const FALSE_LINKER: &[&str] = &["build", "-o", "{out}", "--linker", "false"];

/// How many times [`spawn_output`] tries a compiler that is busy.
const BUSY_TRIES: u32 = 50;
/// How long [`spawn_output`] waits between those tries.
const BUSY_WAIT: Duration = Duration::from_millis(20);

/// `command.output()`, tried again while the executable is busy. A
/// compiler copied for this test (`session_steps_match_the_default_compiler`)
/// can fail with ETXTBSY: another test thread that forks while the copy's
/// write handle is open holds that handle until its child execs.
fn spawn_output(command: &mut Command) -> std::io::Result<Output> {
    let mut tries = 1;
    loop {
        match command.output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < BUSY_TRIES => {
                tries += 1;
                std::thread::sleep(BUSY_WAIT);
            }
            other => return other,
        }
    }
}

struct Run {
    output: Output,
    written: Option<Vec<u8>>,
    time: Duration,
}

fn run(compiler: &Path, cwd: &Path, args: &[String], out: &Path) -> Run {
    let _ = std::fs::remove_file(out);
    let start = Instant::now();
    let output = spawn_output(
        Command::new(compiler)
            .current_dir(cwd)
            // This differential compares the driver's output files byte for byte.
            // The native backend gates compare executions across different encoders.
            .env("VESPER_HYBRID_NATIVE_BACKEND", "0")
            .env("VESPER_HYBRID_NATIVE_ELF", "0")
            .env_remove("VESPER_HYBRID_STATS")
            .args(args),
    )
    .unwrap_or_else(|e| panic!("{}: {e}", compiler.display()));
    let time = start.elapsed();
    let written = std::fs::read(out).ok();
    let _ = std::fs::remove_file(out);
    Run {
        output,
        written,
        time,
    }
}

/// Replace the run's own output paths so both compilers' texts compare.
fn normalized(bytes: &[u8], out: &Path, tag: &str) -> Vec<u8> {
    let text = String::from_utf8_lossy(bytes);
    let name = out.file_name().unwrap().to_string_lossy().into_owned();
    let stem = name.replace(tag, "{tag}");
    text.replace(&name, &stem).into_bytes()
}

#[test]
fn driver_matches_the_default_compiler() {
    let root = repository();
    let default = default_compiler();
    let hybrid = hybrid();
    let scratch = std::env::temp_dir().join(format!("vesper-hybrid-driver-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let mut inputs: Vec<PathBuf> = vec![];
    for (name, text) in PROGRAMS {
        let path = scratch.join(name);
        std::fs::write(&path, text).unwrap();
        inputs.push(path);
    }
    let mut examples: Vec<PathBuf> = std::fs::read_dir(root.join("examples"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ves"))
        .collect();
    examples.sort();
    inputs.extend(examples);
    inputs.push(root.join("examples/loom"));
    inputs.push(root.join("tests/fixtures/packages/workspace/app"));
    inputs.push(root.join("tests/fixtures/packages/reject/unknown_item"));
    // Native verifier policies: a stack budget most entries exceed, one
    // they fit, one that does not parse and one that is not UTF-8.
    for (name, text) in [
        (
            "policy",
            &br#"{"schema":"vesper.native-verifiers/1","stack":{"roots":{"main":1}}}"#[..],
        ),
        (
            "roomy",
            br#"{"schema":"vesper.native-verifiers/1","stack":{"roots":{"main":1048576}}}"#,
        ),
        ("badpolicy", b"{ not json"),
        ("binpolicy", &[0xff, 0xfe]),
    ] {
        std::fs::write(scratch.join(name), text).unwrap();
    }
    let invalid_utf8 = scratch.join("invalid-utf8.ves");
    std::fs::write(&invalid_utf8, [0xff]).unwrap();
    inputs.push(invalid_utf8);
    inputs.push(scratch.join("missing.ves"));

    let sets: Vec<&[&str]> = {
        #[cfg(unix)]
        {
            let mut s = OPTION_SETS.to_vec();
            s.push(FALSE_LINKER);
            s
        }
        #[cfg(not(unix))]
        {
            OPTION_SETS.to_vec()
        }
    };
    let mut mismatches = vec![];
    let (mut d_time, mut h_time, mut runs) = (Duration::ZERO, Duration::ZERO, 0);
    for (i, input) in inputs.iter().enumerate() {
        for (k, set) in sets.iter().enumerate() {
            let mut both = vec![];
            for (tag, compiler) in [("default", &default), ("hybrid", &hybrid)] {
                let out = scratch.join(format!("out-{i}-{k}-{tag}"));
                let mut args: Vec<String> = set
                    .iter()
                    .map(|a| match *a {
                        "{out}" => out.display().to_string(),
                        "{dir}/a.out" => scratch.join("no-such-dir/a.out").display().to_string(),
                        "{policy}" | "{roomy}" | "{badpolicy}" | "{binpolicy}" => {
                            scratch.join(&a[1..a.len() - 1]).display().to_string()
                        }
                        a => a.to_owned(),
                    })
                    .collect();
                args.push(input.display().to_string());
                let r = run(compiler, &scratch, &args, &out);
                both.push((r, out, tag));
            }
            let (d, h) = (&both[0], &both[1]);
            d_time += d.0.time;
            h_time += h.0.time;
            runs += 1;
            let mut diff = vec![];
            if d.0.output.status.code() != h.0.output.status.code() {
                diff.push("exit status");
            }
            if normalized(&d.0.output.stdout, &d.1, d.2)
                != normalized(&h.0.output.stdout, &h.1, h.2)
            {
                diff.push("stdout");
            }
            if normalized(&d.0.output.stderr, &d.1, d.2)
                != normalized(&h.0.output.stderr, &h.1, h.2)
            {
                diff.push("stderr");
            }
            // Objects, archives, wasm components and texts are byte-identical
            // everywhere. Linked native executables embed timestamps/paths on
            // macOS (`N_OSO` path and mtime) and Windows (PE `TimeDateStamp`),
            // so only Linux compares raw linked executable bytes; non-Linux
            // verifies existence while `emit --emit object` checks the object.
            let linked_native = set.first() == Some(&"build")
                && !set.contains(&"--lib")
                && !set.contains(&"--target");
            if cfg!(target_os = "linux") || !linked_native {
                if d.0.written != h.0.written {
                    diff.push("output bytes");
                }
            } else if d.0.written.is_some() != h.0.written.is_some()
                || d.0.written.as_ref().is_some_and(Vec::is_empty)
                || h.0.written.as_ref().is_some_and(Vec::is_empty)
            {
                diff.push("output presence");
            }
            if !diff.is_empty() {
                mismatches.push(format!(
                    "{} {}: {} (default {:?}, hybrid {:?})",
                    set.join(" "),
                    input.display(),
                    diff.join(", "),
                    String::from_utf8_lossy(&d.0.output.stderr),
                    String::from_utf8_lossy(&h.0.output.stderr),
                ));
            }
        }
    }
    let leftovers: Vec<_> = std::fs::read_dir(&scratch)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".vesper.o"))
        .collect();
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!(
        "driver differential: {} inputs x {} option sets = {runs} runs; default {:.2} s, hybrid {:.2} s ({:.3}x); {} differ",
        inputs.len(),
        sets.len(),
        d_time.as_secs_f64(),
        h_time.as_secs_f64(),
        h_time.as_secs_f64() / d_time.as_secs_f64(),
        mismatches.len()
    );
    // A failed link leaves the object file behind in the Rust CLI; the
    // driver must leave exactly the same ones.
    let mut left: Vec<String> = leftovers
        .iter()
        .filter(|n| n.contains("-default"))
        .map(|n| n.replace("-default", "-{tag}"))
        .collect();
    let mut right: Vec<String> = leftovers
        .iter()
        .filter(|n| n.contains("-hybrid"))
        .map(|n| n.replace("-hybrid", "-{tag}"))
        .collect();
    left.sort();
    right.sort();
    assert_eq!(left, right, "object files left behind differ");
    assert!(
        mismatches.is_empty(),
        "the Vesper driver differs from the default CLI on {} runs:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

/// The session and I/O steps the Vesper driver runs itself (hd_step group
/// 1, #1896): what `--target` names (Windows or not), `--tee`'s
/// `vesper-tee` run, whether the input is a package, and the text of an I/O
/// error. Each option set runs on a program, a package, a directory that
/// is not a package, a missing file and a file in a missing directory.
#[test]
fn session_steps_match_the_default_compiler() {
    let root = repository();
    let scratch =
        std::env::temp_dir().join(format!("vesper-hybrid-session-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(scratch.join("plain-dir")).unwrap();
    // Each compiler runs from a copy in its own directory, so `--tee` looks
    // for `vesper-tee` in the same places for both: Bazel builds the tools
    // beside `//:bin/vesper` (at `../crates/vesper-tools/bin`) but not beside
    // the hybrid.
    let alone = |exe: PathBuf, tag: &str| -> PathBuf {
        let dir = scratch.join(format!("bin-{tag}"));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join(exe.file_name().unwrap());
        std::fs::copy(&exe, &copy).unwrap_or_else(|e| panic!("copy {}: {e}", exe.display()));
        copy
    };
    let default = alone(default_compiler(), "default");
    let hybrid = alone(hybrid(), "hybrid");
    let program = scratch.join("ok.ves");
    std::fs::write(&program, "fn main() -> i64 {\n    40 + 2\n}\n").unwrap();
    let inputs = [
        program,
        root.join("examples/loom"),
        scratch.join("plain-dir"),
        scratch.join("missing.ves"),
        scratch.join("no-such-dir/x.ves"),
    ];
    let sets: &[&[&str]] = &[
        &["check"],
        &["build", "-o", "{out}", "--tee"],
        &["build", "-o", "{out}", "--target", "x86_64-pc-windows-msvc"],
        &["build", "-o", "{out}", "--target", "x86_64-windows"],
        &["build", "-o", "{out}", "--target", "aarch64-apple-darwin"],
        &[
            "build",
            "-o",
            "{out}",
            "--target",
            "x86_64-unknown-linux-gnu",
        ],
        &["build", "-o", "{out}", "--target", "not-a-triple"],
        &[
            "emit",
            "--emit",
            "object",
            "--target",
            "x86_64-pc-windows-msvc",
        ],
    ];
    let mut mismatches = vec![];
    let mut runs = 0;
    for (i, input) in inputs.iter().enumerate() {
        for (k, set) in sets.iter().enumerate() {
            let mut both = vec![];
            for (tag, compiler) in [("default", &default), ("hybrid", &hybrid)] {
                let out = scratch.join(format!("out-{i}-{k}-{tag}"));
                let mut args: Vec<String> = set
                    .iter()
                    .map(|a| match *a {
                        "{out}" => out.display().to_string(),
                        a => a.to_owned(),
                    })
                    .collect();
                args.push(input.display().to_string());
                let r = run(compiler, &scratch, &args, &out);
                both.push((r, out, tag));
            }
            runs += 1;
            let (d, h) = (&both[0], &both[1]);
            let mut diff = vec![];
            if d.0.output.status.code() != h.0.output.status.code() {
                diff.push("exit status");
            }
            for (what, a, b) in [
                ("stdout", &d.0.output.stdout, &h.0.output.stdout),
                ("stderr", &d.0.output.stderr, &h.0.output.stderr),
            ] {
                if normalized(a, &d.1, d.2) != normalized(b, &h.1, h.2) {
                    diff.push(what);
                }
            }
            if d.0.written.is_some() != h.0.written.is_some() {
                diff.push("output presence");
            }
            if !diff.is_empty() {
                mismatches.push(format!(
                    "{} {}: {} (default {:?}, hybrid {:?})",
                    set.join(" "),
                    input.display(),
                    diff.join(", "),
                    String::from_utf8_lossy(&d.0.output.stderr),
                    String::from_utf8_lossy(&h.0.output.stderr),
                ));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!("session steps: {runs} runs, {} differ", mismatches.len());
    assert!(
        mismatches.is_empty(),
        "the Vesper driver differs from the default CLI on {} runs:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

/// The compile commands really run in the Vesper driver, and the others
/// in the Rust CLI.
#[test]
fn compile_commands_run_in_the_vesper_driver() {
    let root = repository();
    let passes = |args: &[&str]| -> u64 {
        let output = Command::new(hybrid())
            .current_dir(&root)
            .env("VESPER_HYBRID_STATS", "1")
            .args(args)
            .output()
            .expect("run vesper-hybrid");
        let stderr = String::from_utf8_lossy(&output.stderr);
        stderr
            .lines()
            .find_map(|l| l.strip_prefix("vesper-hybrid: the driver ran "))
            .and_then(|l| l.split(' ').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("no driver report in {stderr:?}"))
    };
    assert!(passes(&["check", "examples/counter.ves"]) >= 4);
    assert!(passes(&["emit", "--emit", "ir", "examples/counter.ves"]) >= 6);
    // Argument errors stop before the first pass.
    assert_eq!(passes(&["check", "--fuel"]), 0);
    // Other commands are the Rust CLI's.
    assert_eq!(passes(&["fmt", "--help"]), 0);
}

#[cfg(target_os = "linux")]
#[test]
fn native_driver_writes_the_published_object_and_reports_write_errors() {
    let scratch =
        std::env::temp_dir().join(format!("vesper-published-object-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let source = scratch.join("main.ves");
    let output = scratch.join("main.o");
    std::fs::write(&source, "fn main() -> i64 { 42 }").unwrap();

    let emit = |path: &Path| {
        Command::new(hybrid())
            .env("VESPER_HYBRID_SWAPS", "all")
            .env("VESPER_HYBRID_DRIVER_NATIVE", "1")
            .env_remove("VESPER_HYBRID_NATIVE_BACKEND")
            .env_remove("VESPER_HYBRID_NATIVE_ELF")
            .env("VESPER_HYBRID_STATS", "1")
            .args(["emit", "--emit", "object", "-o"])
            .arg(path)
            .arg(&source)
            .output()
            .unwrap()
    };
    let written = emit(&output);
    let stderr = String::from_utf8_lossy(&written.stderr);
    assert!(written.status.success(), "{stderr}");
    assert!(
        stderr.contains("driver built 1 native objects with @vesper/native-lib"),
        "{stderr}"
    );
    if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
        assert!(stderr.contains("native_backend emitted 1 "), "{stderr}");
        assert!(stderr.contains("native_elf wrote 1 "), "{stderr}");
    }
    let bytes = std::fs::read(output).unwrap();
    assert!(object::File::parse(bytes.as_slice()).is_ok());

    let failed = emit(&scratch);
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(stderr.contains("Is a directory"), "{stderr}");
    std::fs::remove_dir_all(scratch).unwrap();
}

/// The most corpus programs the CLIF differential may leave to Rust:
/// `emit --emit clif` answers from @vesper/native-lib for the rest (#4557).
const CLIF_MAX_RUST_FALLBACKS: u64 = 0;
/// The fewest corpus programs whose CLIF the driver must answer.
const CLIF_MIN_ANSWERED: u64 = 1;
/// The stats line of the native driver after the three planner lines.
const CLIF_STATS_PREFIX: &str = "vesper-hybrid: driver built ";
const CLIF_STATS_OBJECTS: &str = " native objects with @vesper/native-lib";

/// `vesper emit --emit clif` (#4557): the driver asks @vesper/native-lib
/// for the text, which has Rust's `; <instance key>` header per function
/// (and `; <key>::cold#<index>` per outlined helper). Over every corpus
/// program with a `main` (every `VESPER_CLIF_STRIDE`th), with and without
/// `--no-opt`, the text must equal the default compiler's byte for byte.
/// Programs native-lib declines go back to Rust and are counted: the test
/// asserts at least [`CLIF_MIN_ANSWERED`] answers.
#[cfg(target_os = "linux")]
#[test]
fn native_driver_prints_the_clif_the_default_compiler_prints() {
    let root = repository();
    let default = default_compiler();
    let hybrid = hybrid();
    let stride: usize = std::env::var("VESPER_CLIF_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .max(1);
    let mut files = vec![];
    for dir in ["examples", "tests/fixtures"] {
        ves_files(&root.join(dir), &mut files);
    }
    let files: Vec<PathBuf> = files
        .into_iter()
        .filter(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains("fn main")))
        .step_by(stride)
        .collect();
    let mut answered = 0;
    let mut fell_back = 0;
    let mut failures = vec![];
    for path in &files {
        let relative = path
            .strip_prefix(&root)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        for no_opt in [false, true] {
            let mut args = vec!["emit", "--emit", "clif"];
            if no_opt {
                args.push("--no-opt");
            }
            args.push(&relative);
            let reference = Command::new(&default)
                .current_dir(&root)
                .args(&args)
                .output()
                .unwrap();
            let got = Command::new(&hybrid)
                .current_dir(&root)
                .env("VESPER_HYBRID_SWAPS", "all")
                .env("VESPER_HYBRID_DRIVER_NATIVE", "1")
                .env("VESPER_HYBRID_DRIVER_CLIF", "1")
                .env("VESPER_HYBRID_STATS", "1")
                .args(&args)
                .output()
                .unwrap();
            let (built, stderr) = stat(&got.stderr, CLIF_STATS_PREFIX, CLIF_STATS_OBJECTS);
            let fallbacks: u64 = String::from_utf8_lossy(&got.stderr)
                .lines()
                .filter(|l| l.starts_with(CLIF_STATS_PREFIX) && l.contains(CLIF_STATS_OBJECTS))
                .filter_map(|l| l.split('(').nth(1)?.split(' ').next()?.parse().ok())
                .next()
                .unwrap_or(0);
            answered += built;
            fell_back += fallbacks;
            let label = format!("{relative}{}", if no_opt { " --no-opt" } else { "" });
            if got.status.code() != reference.status.code() || got.stdout != reference.stdout {
                failures.push(format!(
                    "{label}: {}",
                    check_first_difference(&reference.stdout, &got.stdout)
                ));
            } else if stderr != reference.stderr {
                failures.push(format!("{label}: stderr differs"));
            }
        }
    }
    eprintln!("clif: {answered} answered by native-lib, {fell_back} fell back to Rust");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        answered >= CLIF_MIN_ANSWERED,
        "native-lib answered {answered}"
    );
    let excess_fallbacks = fell_back.saturating_sub(CLIF_MAX_RUST_FALLBACKS);
    assert_eq!(excess_fallbacks, 0, "{fell_back} fell back");
}

/// The first line where two texts differ, for a failure message.
fn check_first_difference(want: &[u8], got: &[u8]) -> String {
    let want = String::from_utf8_lossy(want);
    let got = String::from_utf8_lossy(got);
    for (n, (w, g)) in want.lines().zip(got.lines()).enumerate() {
        if w != g {
            return format!("line {}: want {w:?}, got {g:?}", n + 1);
        }
    }
    format!(
        "{} lines, want {}",
        got.lines().count(),
        want.lines().count()
    )
}

/// Help, the version banner, no arguments and an unknown command: the
/// driver's help path and the commands it hands back to the Rust CLI.
#[test]
fn help_and_version_match() {
    let default = default_compiler();
    let hybrid = hybrid();
    for args in [
        &["--help"][..],
        &["--version"],
        &[],
        &["check", "--help"],
        &["build", "-h", "--fuel"],
        &["nope"],
    ] {
        let d = Command::new(&default).args(args).output().unwrap();
        let h = Command::new(&hybrid).args(args).output().unwrap();
        assert_eq!(d.status.code(), h.status.code(), "{args:?}");
        assert_eq!(d.stdout, h.stdout, "{args:?}");
        assert_eq!(d.stderr, h.stderr, "{args:?}");
    }
}

/// Every `.ves` file under `dir`, sorted.
fn ves_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            ves_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "ves") {
            out.push(path);
        }
    }
}

/// The count the hybrid's `VESPER_HYBRID_STATS=1` report gives after
/// `prefix`, and stderr without the report.
fn stat(stderr: &[u8], prefix: &str, what: &str) -> (u64, Vec<u8>) {
    let text = String::from_utf8_lossy(stderr);
    let mut n = 0;
    let mut rest = String::new();
    for line in text.split_inclusive('\n') {
        if let Some(tail) = line.strip_prefix(prefix)
            && tail.contains(what)
        {
            n = tail
                .split(' ')
                .next()
                .and_then(|w| w.parse().ok())
                .unwrap_or(0);
        } else if !line.starts_with("vesper-hybrid: ") {
            rest.push_str(line);
        }
    }
    (n, rest.into_bytes())
}

/// Files where the Vesper AST optimizer settles an equal-cost tie
/// differently from egg (the accepted ties of tests/differential.rs), so
/// their optimized components differ from the default compiler's.
const OPTIMIZE_EQUAL_COST_TIES: &[&str] = &[
    "examples/traits/shapes.ves",
    "tests/fixtures/bounded_generics/nested.ves",
    "tests/fixtures/native_handlers/shared_locals.ves",
    "tests/fixtures/wide_literals.ves",
];

struct WasmRun {
    output: Output,
    written: Option<Vec<u8>>,
    time: Duration,
    out: PathBuf,
}

const WASM_STATS_PREFIX: &str = "vesper-hybrid: driver built ";
const WASM_STATS_COMPONENTS: &str = " wasm components ";
const WASM_STATS_NO_FALLBACK: &str = "wasm components in Vesper (0 fell back to Rust)";

#[test]
fn wasm_driver_reports_output_path_and_rename_errors() {
    let scratch =
        std::env::temp_dir().join(format!("vesper-wasm-no-filename-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let input = scratch.join("main.ves");
    std::fs::write(&input, "fn main() -> i64 { 42 }").unwrap();
    let occupied = scratch.join("occupied");
    std::fs::create_dir(&occupied).unwrap();
    let marker = occupied.join("keep");
    std::fs::write(&marker, "preserve me").unwrap();
    let default = default_compiler();
    let hybrid = hybrid();
    let run = |compiler: &Path, path, stats| {
        Command::new(compiler)
            .current_dir(&scratch)
            .env_remove("VESPER_HYBRID_DRIVER_WASM")
            .env("VESPER_HYBRID_STATS", stats)
            .args(["build", "--target", "wasm32-wasip2", "-o", path])
            .arg(&input)
            .output()
            .unwrap()
    };
    let paths = ["", ".", "..", "/", "child/..", "occupied"];
    #[cfg(windows)]
    let paths = paths
        .into_iter()
        .chain(["C:", "C:.", r"\\?\C:", r"\\server\share"]);
    for path in paths {
        let rust = run(&default, path, "0");
        let vesper = run(&hybrid, path, "1");
        let report = String::from_utf8_lossy(&vesper.stderr);
        assert!(
            report
                .lines()
                .any(|line| line.starts_with(WASM_STATS_PREFIX)
                    && line.ends_with(WASM_STATS_NO_FALLBACK)),
            "{path:?}: {vesper:?}"
        );
        let (_, stderr) = stat(&vesper.stderr, WASM_STATS_PREFIX, WASM_STATS_COMPONENTS);
        assert!(!rust.status.success(), "{path:?}: {rust:?}");
        assert_eq!(vesper.status.code(), rust.status.code(), "{path:?}");
        assert_eq!(vesper.stdout, rust.stdout, "{path:?}");
        assert_eq!(stderr, rust.stderr, "{path:?}");
    }
    assert_eq!(std::fs::read(&marker).unwrap(), b"preserve me");
    assert_eq!(std::fs::read_dir(&scratch).unwrap().count(), 2);
    #[cfg(windows)]
    {
        // A relative file exercises GetFullPathNameW. Replacing a read-only
        // file also exercises the FileRenameInfoEx retry.
        let path = "read-only.wasm";
        let output = scratch.join(path);
        let seed = || {
            std::fs::write(&output, b"old").unwrap();
            let mut permissions = std::fs::metadata(&output).unwrap().permissions();
            permissions.set_readonly(true);
            std::fs::set_permissions(&output, permissions).unwrap();
        };
        seed();
        let rust = run(&default, path, "0");
        assert!(rust.status.success(), "{rust:?}");
        let expected = std::fs::read(&output).unwrap();
        seed();
        let vesper = run(&hybrid, path, "1");
        assert!(vesper.status.success(), "{vesper:?}");
        assert!(
            String::from_utf8_lossy(&vesper.stderr)
                .lines()
                .any(|line| line.starts_with(WASM_STATS_PREFIX)
                    && line.ends_with(WASM_STATS_NO_FALLBACK)),
            "{vesper:?}"
        );
        let (_, stderr) = stat(&vesper.stderr, WASM_STATS_PREFIX, WASM_STATS_COMPONENTS);
        assert_eq!(vesper.stdout, rust.stdout);
        assert_eq!(stderr, rust.stderr);
        assert_eq!(std::fs::read(&output).unwrap(), expected);
    }
    std::fs::remove_dir_all(scratch).unwrap();
}

#[cfg(any(unix, windows))]
#[test]
fn wasm_driver_reports_temporary_open_errors() {
    use std::process::Stdio;

    let scratch =
        std::env::temp_dir().join(format!("vesper-wasm-no-parent-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let input = scratch.join("main.ves");
    std::fs::write(&input, "fn main() -> i64 { 42 }").unwrap();
    let paths = [PathBuf::from("missing//./out.wasm")];
    #[cfg(windows)]
    let paths = paths.into_iter().chain([
        scratch.join(r"missing\..\absent\out.wasm"),
        PathBuf::from(format!(
            r"{}\missing\.\out.wasm",
            scratch.canonicalize().unwrap().display()
        )),
    ]);
    let run = |compiler: &Path, path: &Path, stats| {
        let child = Command::new(compiler)
            .current_dir(&scratch)
            .env_remove("VESPER_HYBRID_DRIVER_WASM")
            .env("VESPER_HYBRID_STATS", stats)
            .args(["build", "--target", "wasm32-wasip2", "-o"])
            .arg(path)
            .arg(&input)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let name = format!(".vesper-tmp-{}-0", child.id());
        (child.wait_with_output().unwrap(), name)
    };
    let default = default_compiler();
    let hybrid = hybrid();
    for path in paths {
        let (rust, rust_temp) = run(&default, &path, "0");
        let (vesper, vesper_temp) = run(&hybrid, &path, "1");
        let report = String::from_utf8_lossy(&vesper.stderr);
        assert!(
            report
                .lines()
                .any(|line| line.starts_with(WASM_STATS_PREFIX)
                    && line.ends_with(WASM_STATS_NO_FALLBACK)),
            "{path:?}: {vesper:?}"
        );
        let (_, stderr) = stat(&vesper.stderr, WASM_STATS_PREFIX, WASM_STATS_COMPONENTS);
        let expected = String::from_utf8_lossy(&rust.stderr);
        let staged = path.parent().unwrap().join(&rust_temp);
        assert!(
            expected.contains(staged.to_string_lossy().as_ref()),
            "{path:?}: {expected}"
        );
        assert!(!rust.status.success(), "{path:?}");
        assert_eq!(vesper.status.code(), rust.status.code(), "{path:?}");
        assert_eq!(vesper.stdout, rust.stdout, "{path:?}");
        assert_eq!(
            String::from_utf8_lossy(&stderr).replace(&vesper_temp, "{temp}"),
            expected.replace(&rust_temp, "{temp}"),
            "{path:?}"
        );
    }
    assert_eq!(std::fs::read_dir(&scratch).unwrap().count(), 1);
    std::fs::remove_dir_all(scratch).unwrap();
}

#[test]
fn wasm_driver_counts_fallback_before_input_encoding() {
    let scratch = std::env::temp_dir().join(format!("vesper-wasm-fallback-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let input = scratch.join("main.ves");
    std::fs::write(&input, "fn main() -> i64 { 42 }").unwrap();
    let run = wasm_run(
        &hybrid(),
        &scratch,
        "out.wasm",
        &input,
        false,
        &[
            ("VESPER_HYBRID_DRIVER_WASM", "0"),
            ("VESPER_HYBRID_STATS", "1"),
        ],
    );
    std::fs::remove_dir_all(scratch).unwrap();
    assert!(run.output.status.success() && run.written.is_some());
    let stats = String::from_utf8_lossy(&run.output.stderr);
    assert!(
        stats.lines().any(|line| line
            == concat!(
                "vesper-hybrid: driver built ",
                "0 wasm components in Vesper (1 fell back to Rust)"
            )),
        "{stats}"
    );
}

fn wasm_run(
    compiler: &Path,
    scratch: &Path,
    name: &str,
    input: &Path,
    no_opt: bool,
    env: &[(&str, &str)],
) -> WasmRun {
    let out = scratch.join(name);
    let _ = std::fs::remove_file(&out);
    let mut c = Command::new(compiler);
    c.current_dir(scratch)
        .env_remove("VESPER_HYBRID_STATS")
        .env_remove("VESPER_HYBRID_DRIVER_WASM")
        .args(["build", "--target", "wasm32-wasip2", "-o"])
        .arg(&out);
    if no_opt {
        c.arg("--no-opt");
    }
    c.arg(input);
    for (k, v) in env {
        c.env(k, v);
    }
    let start = Instant::now();
    let output = c.output().unwrap();
    let time = start.elapsed();
    let written = std::fs::read(&out).ok();
    let _ = std::fs::remove_file(&out);
    WasmRun {
        output,
        written,
        time,
        out,
    }
}

/// What differs between two runs (output paths normalized).
fn wasm_diff(a: &WasmRun, b: &WasmRun) -> Vec<&'static str> {
    let norm = |bytes: &[u8], out: &Path| {
        let name = out.file_name().unwrap().to_string_lossy().into_owned();
        String::from_utf8_lossy(bytes).replace(&name, "{out}")
    };
    let mut diff = vec![];
    if a.output.status.code() != b.output.status.code() {
        diff.push("exit status");
    }
    if norm(&a.output.stdout, &a.out) != norm(&b.output.stdout, &b.out) {
        diff.push("stdout");
    }
    if norm(&a.output.stderr, &a.out) != norm(&b.output.stderr, &b.out) {
        diff.push("stderr");
    }
    if a.written != b.written {
        diff.push("component bytes");
    }
    diff
}

#[test]
fn wasm_driver_reports_recursive_and_deep_exports() {
    use std::fmt::Write;

    let scratch =
        std::env::temp_dir().join(format!("vesper-wasm-export-depth-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let input = scratch.join("main.ves");
    let default = default_compiler();
    let hybrid = hybrid();
    let recursive = "struct Node { next: Option[Box[Node]] }\n";
    // The leaf scalar counts toward the WIT type depth.
    let mut nested = String::from("struct Layer0 { leaf: u64 }\n");
    for level in 1..32 {
        writeln!(nested, "struct Layer{level} {{ next: Layer{} }}", level - 1).unwrap();
    }
    for (source, refusal) in [
        (
            format!("{recursive}fn main(x: Option[Node]) -> u64 {{ 42 }}"),
            Some("recursive or too deeply nested type Node"),
        ),
        (format!("{nested}fn main(x: Layer30) -> u64 {{ 42 }}"), None),
        (
            format!("{nested}fn main(x: Layer31) -> u64 {{ 42 }}"),
            Some("recursive or too deeply nested type u64"),
        ),
        (
            format!("{recursive}fn main(a: (Unit, u64), b: Option[Node]) -> u64 {{ 42 }}"),
            Some("Unit inside an exported aggregate"),
        ),
    ] {
        std::fs::write(&input, &source).unwrap();
        for no_opt in [false, true] {
            let rust = wasm_run(&default, &scratch, "r.wasm", &input, no_opt, &[]);
            if let Some(refusal) = refusal {
                assert_eq!(rust.output.status.code(), Some(1), "{:?}", rust.output);
                assert!(rust.written.is_none());
                let diagnostic = String::from_utf8_lossy(&rust.output.stderr);
                assert_eq!(
                    diagnostic.lines().next().unwrap(),
                    format!("vesper: wasm32-wasip2: unsupported ExportType: {refusal}")
                );
            } else {
                assert!(
                    rust.output.status.success() && rust.written.is_some(),
                    "{:?}",
                    rust.output
                );
            }
            let mut vesper = wasm_run(
                &hybrid,
                &scratch,
                "v.wasm",
                &input,
                no_opt,
                &[("VESPER_HYBRID_STATS", "1")],
            );
            let report = String::from_utf8_lossy(&vesper.output.stderr);
            assert!(
                report
                    .lines()
                    .any(|line| line.starts_with(WASM_STATS_PREFIX)
                        && line.ends_with(WASM_STATS_NO_FALLBACK)),
                "{report}"
            );
            let (_, stderr) = stat(
                &vesper.output.stderr,
                WASM_STATS_PREFIX,
                WASM_STATS_COMPONENTS,
            );
            vesper.output.stderr = stderr;
            assert!(
                wasm_diff(&rust, &vesper).is_empty(),
                "Rust {:?}, Vesper {:?}",
                rust.output,
                vesper.output
            );
        }
    }
    std::fs::remove_dir_all(&scratch).unwrap();
}

#[test]
fn wasm_driver_reports_wit_refusals() {
    let scratch = std::env::temp_dir().join(format!("vesper-wit-refusals-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let input = scratch.join("main.ves");
    let default = default_compiler();
    let hybrid = hybrid();
    for (source, message, is_wit_refusal) in [
        (
            "fn main(foo_bar: u64, foo__bar: u64) -> u64 { wrapping_add(foo_bar, foo__bar) }",
            "encoding: program WIT: param `foo-bar` is defined more than once",
            true,
        ),
        (
            "enum Example { CaseA, Case_A }
             enum Empty {}
             struct FooBar { x: u64 }
             struct Foo_Bar { y: u64 }
             fn main(e: Example, z: Empty, a: FooBar, b: Foo_Bar) -> u64 { wrapping_add(a.x, b.y) }",
            "encoding: program WIT: name `foo-bar` is defined more than once",
            true,
        ),
        (
            "enum Empty {}
             fn main(x: Empty, foo_bar: u64, foo__bar: u64) -> u64 { 42 }",
            "encoding: program WIT: empty variant",
            true,
        ),
        (
            "enum Example { FooBar, Foo_Bar }
             fn main(a: Example, foo_bar: u64, foo__bar: u64) -> u64 { 42 }",
            "encoding: program WIT: duplicate case `foo-bar`",
            true,
        ),
        (
            "struct Main { n: u64 } fn main(x: Main) -> u64 { x.n }",
            "encoding: program WIT: duplicate name `main`",
            true,
        ),
        (
            "linear effect Ask { fn ask() -> i64; }
             fn main(foo_bar: u64, foo__bar: u64) -> i64 {
                 handle Ask in { Ask::ask() } with {
                     return x => x,
                     ask(k) => { let j = k; j(7) },
                 }
             }",
            "unsupported FirstClassContinuation in ",
            false,
        ),
    ] {
        std::fs::write(&input, source).unwrap();
        for no_opt in [false, true] {
            let rust = wasm_run(&default, &scratch, "r.wasm", &input, no_opt, &[]);
            assert_eq!(rust.output.status.code(), Some(1), "{:?}", rust.output);
            assert!(rust.written.is_none());
            let diagnostic = String::from_utf8_lossy(&rust.output.stderr);
            let detail = diagnostic.strip_prefix("vesper: wasm32-wasip2: ").unwrap();
            if is_wit_refusal {
                assert_eq!(detail.trim_end(), message);
            } else {
                assert!(detail.starts_with(message), "{diagnostic}");
            }
            let mut vesper = wasm_run(
                &hybrid,
                &scratch,
                "v.wasm",
                &input,
                no_opt,
                &[("VESPER_HYBRID_STATS", "1")],
            );
            if is_wit_refusal {
                let report = String::from_utf8_lossy(&vesper.output.stderr);
                assert!(
                    report
                        .lines()
                        .any(|line| line.starts_with(WASM_STATS_PREFIX)
                            && line.ends_with(WASM_STATS_NO_FALLBACK)),
                    "{source}: {report}"
                );
            }
            let (_, stderr) = stat(
                &vesper.output.stderr,
                WASM_STATS_PREFIX,
                WASM_STATS_COMPONENTS,
            );
            vesper.output.stderr = stderr;
            assert!(
                wasm_diff(&rust, &vesper).is_empty(),
                "{source}: {:?}",
                vesper.output
            );
            let legacy = wasm_run(
                &hybrid,
                &scratch,
                "legacy.wasm",
                &input,
                no_opt,
                &[("VESPER_HYBRID_DRIVER_WASM", "0")],
            );
            assert!(
                wasm_diff(&rust, &legacy).is_empty(),
                "{source}: {:?}",
                legacy.output
            );
        }
    }
    std::fs::remove_dir_all(&scratch).unwrap();
}

#[test]
fn wasm_driver_reports_function_block_limit() {
    let scratch =
        std::env::temp_dir().join(format!("vesper-wasm-block-limit-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let input = scratch.join("main.ves");
    let branches = "if x { n = wrapping_add(n, 1); }\n".repeat(1400);
    let body = format!("let mut n: u64 = 0;\n{branches}n");
    let entry_limit = format!("fn main(in x: bool) -> u64 {{ {body} }}\n");
    let earlier_operation = format!(
        "fn large(x: bool) -> u64 {{ {body} }}\n\
         fn main(in x: bool) -> u64 {{\n\
             let mut s = ChunkSeq::new[u64]();\n\
             s.push(1);\n\
             wrapping_add(s.len(), large(x))\n\
         }}\n"
    );
    // The unoptimized graph reaches the bound without timing the optimizer
    // on a deliberately oversized function.
    let default = default_compiler();
    let hybrid = hybrid();
    for (source, diagnostic, require_no_fallback) in [
        (
            entry_limit,
            "vesper: wasm32-wasip2: limit: main: more than 4096 blocks",
            true,
        ),
        (
            earlier_operation,
            "vesper: wasm32-wasip2: unsupported Operation in 'main': IR operation unknown to the Wasm backend",
            false,
        ),
    ] {
        std::fs::write(&input, source).unwrap();
        let rust = wasm_run(&default, &scratch, "r.wasm", &input, true, &[]);
        let mut vesper = wasm_run(
            &hybrid,
            &scratch,
            "v.wasm",
            &input,
            true,
            &[("VESPER_HYBRID_STATS", "1")],
        );
        if require_no_fallback {
            let report = String::from_utf8_lossy(&vesper.output.stderr);
            assert!(
                report
                    .lines()
                    .any(|line| line.starts_with(WASM_STATS_PREFIX)
                        && line.ends_with(WASM_STATS_NO_FALLBACK)),
                "{report}"
            );
        }
        let (_, stderr) = stat(
            &vesper.output.stderr,
            WASM_STATS_PREFIX,
            WASM_STATS_COMPONENTS,
        );
        vesper.output.stderr = stderr;
        assert_eq!(rust.output.status.code(), Some(1), "{:?}", rust.output);
        assert!(rust.written.is_none());
        assert_eq!(
            String::from_utf8_lossy(&rust.output.stderr).lines().next(),
            Some(diagnostic)
        );
        assert!(
            wasm_diff(&rust, &vesper).is_empty(),
            "Rust {:?}, Vesper {:?}",
            rust.output,
            vesper.output
        );
    }
    std::fs::remove_dir_all(&scratch).unwrap();
}

// The default Wasm backend emits trapping components for these lexical-region
// programs. Use the Rust evaluator as the runtime reference for this set.
const WASM_REGION_EVALUATOR_CASES: &[(&str, Option<&str>)] = &[
    ("tests/fixtures/regions/accounting.ves", None),
    ("tests/fixtures/regions/aggregates.ves", None),
    ("tests/fixtures/regions/commit_reclaim.ves", None),
    (
        "tests/fixtures/regions/fault_bound.ves",
        Some("vesper: region bound exhausted:"),
    ),
    (
        "tests/fixtures/regions/fault_stale.ves",
        Some("vesper: region handle is stale"),
    ),
    ("tests/fixtures/regions/linear_take.ves", None),
    ("tests/fixtures/regions/nested_functions.ves", None),
    ("tests/fixtures/regions/recursion.ves", None),
    (
        "tests/fixtures/verified_codegen/region_exhausted.ves",
        Some("vesper: region bound exhausted:"),
    ),
    ("tests/fixtures/verified_codegen/region_fail.ves", None),
    ("tests/fixtures/verified_codegen/regions.ves", None),
    ("tests/fixtures/verified_codegen/syntax_pages.ves", None),
];

fn check_wasm_execution(
    default: &Path,
    input: &Path,
    result: &WasmRun,
    fault: Option<&str>,
    tag: &str,
) {
    assert!(result.output.status.success(), "{tag}: {:?}", result.output);
    let evaluator = Command::new(default)
        .arg("run")
        .arg(input)
        .output()
        .unwrap();
    let wasmtime = std::env::var_os("WASMTIME_BIN").unwrap_or_else(|| "wasmtime".into());
    let bytes = result.written.as_ref().expect("component was not written");
    std::fs::write(&result.out, bytes).unwrap();
    let run = Command::new(wasmtime)
        .args(["run", "--invoke", "main()"])
        .arg(&result.out)
        .output();
    std::fs::remove_file(&result.out).unwrap();
    let run = run.expect(
        "Wasmtime is required for Wasm execution parity. Set WASMTIME_BIN or add it to PATH.",
    );
    if let Some(fault) = fault {
        let diagnostic = String::from_utf8_lossy(&evaluator.stderr);
        assert!(
            !evaluator.status.success() && diagnostic.starts_with(fault),
            "{tag}: {evaluator:?}"
        );
        let trap = String::from_utf8_lossy(&run.stderr);
        assert!(
            !run.status.success() && trap.contains("wasm `unreachable` instruction executed"),
            "{tag}: {run:?}"
        );
        assert_eq!(run.stdout, evaluator.stdout, "{tag}: output before fault");
    } else {
        assert!(evaluator.status.success(), "{tag}: {evaluator:?}");
        assert!(
            run.status.success() && run.stderr.is_empty(),
            "{tag}: {run:?}"
        );
        let expected = String::from_utf8_lossy(&evaluator.stdout);
        // Wasmtime prints WAVE records without the Vesper constructor name.
        let expected = expected.replace("Point { x: 11, y: 2 }", "{x: 11, y: 2}");
        assert_eq!(
            String::from_utf8_lossy(&run.stdout).trim_end(),
            expected.trim_end(),
            "{tag}"
        );
    }
}

/// `vesper build --target wasm32-wasip2` (#1895): the Vesper driver encodes
/// the checked world through the session, builds the component with
/// @vesper/wasm-backend and @vesper/wit-component and writes it itself.
///
/// Over every corpus program with a `main` (every `VESPER_WASM_STRIDE`th
/// under Bazel), with and without `--no-opt`:
/// - the hybrid agrees byte for byte (exit status, stdout, stderr,
///   component) with itself on the Rust pass (`VESPER_HYBRID_DRIVER_WASM=0`,
///   the `wasm` swap inside `wasm_backend::compile`), which is what the
///   driver replaces;
/// - against the default compiler, the allowed differences are the two the
///   wasm swap already has: programs the port lowers and Rust refuses
///   (loops, wide integers; tests/self_host_wasm_backend.rs runs them) and
///   the optimizer's accepted equal-cost ties. Selected components also check
///   execution against the Rust evaluator.
///
/// `VESPER_WASM_RUST_REFERENCE_ONLY=1` skips the legacy hybrid comparison.
/// The standalone compiler comparisons, evaluator checks and fallback
/// assertions still run.
#[test]
fn wasm_build_matches_the_rust_pass() {
    let root = repository();
    let default = default_compiler();
    let hybrid = hybrid();
    assert_ne!(
        default.canonicalize().unwrap(),
        hybrid.canonicalize().unwrap(),
        "the standalone Wasm reference must use the default compiler"
    );
    let rust_reference_only =
        std::env::var("VESPER_WASM_RUST_REFERENCE_ONLY").as_deref() == Ok("1");
    let stride: usize = std::env::var("VESPER_WASM_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .max(1);
    let mut files = vec![];
    for dir in ["bootstrap/corpus", "examples", "tests/fixtures"] {
        ves_files(&root.join(dir), &mut files);
    }
    let mut files: Vec<PathBuf> = files
        .into_iter()
        .filter(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains("fn main")))
        .step_by(stride)
        .collect();
    let scratch = std::env::temp_dir().join(format!("vesper-hybrid-wasm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    for (name, source) in [
        ("missing-entry.ves", "fn other() -> i64 { 42 }"),
        (
            "colliding-wit-fields.ves",
            "struct Thing { aB: i64, a_b: i64 } fn main(x: Thing) -> i64 { 42 }",
        ),
        (
            "generic-empty-export.ves",
            "struct Holder[T] {} fn main(x: Holder[i64]) -> i64 { 42 }",
        ),
        ("unit-export.ves", "fn main() -> (Unit, i64) { ((), 42) }"),
        ("tuple-unit-parameter.ves", "fn main(x: ()) -> u64 { 42 }"),
        (
            "tuple-unit-export.ves",
            "fn main() -> ((), i64) { ((), 42) }",
        ),
        ("unit-result.ves", "fn main() -> () { () }"),
        ("never-export.ves", "fn main(x: (Never, i64)) -> i64 { 42 }"),
        ("generic-entry.ves", "fn main[T](in x: T) -> i64 { 42 }"),
        ("inout-entry.ves", "fn main(inout x: i64) -> i64 { x }"),
        ("float32-export.ves", "fn main(x: f32) -> f32 { x }"),
        ("str-export.ves", "fn main(x: Str) -> i64 { 42 }"),
        (
            "flat-entry-params.ves",
            "fn main(a: (i64, i64, i64, i64, i64, i64, i64, i64, i64), b: (i64, i64, i64, i64, i64, i64, i64, i64)) -> i64 { 42 }",
        ),
        (
            "function-export.ves",
            "fn main(x: fn(i64) -> i64) -> i64 { x(42) }",
        ),
        (
            "slice-export.ves",
            "fn main(xs: Slice[u8]) -> u64 { xs.len() }",
        ),
        (
            "open-entry-row.ves",
            "fn main[r: eff]() -> i64 eff [r] { 42 }",
        ),
        (
            "unhandled-entry-effect.ves",
            "effect Ping { fn ping(); } fn main() eff [Ping] { Ping::ping(); }",
        ),
        (
            "direct-inout-effect-argument.ves",
            "effect Inc { fn inc(inout x: i64); } fn main() -> i64 { let mut x = 40; handle Inc in { Inc::inc(inout x); x } with { return n => n, inc(n, k) => { n = 1; 7 }, } }",
        ),
        (
            "generic-inout-effect-argument.ves",
            "effect Inc { fn inc(inout x: i64); } fn work[T: copy](x: T) -> i64 { let mut n = 40; handle Inc in { Inc::inc(inout n); n } with { return v => v, inc(v, k) => { v = 1; 7 }, } } fn main() -> i64 { work(42i64) }",
        ),
        (
            "generic-effect-handler.ves",
            "effect Source[T] { fn get() -> T; } fn main() -> i64 { handle Source[fn(i64) -> i64] in { let f = Source::get(); f(42) } with { return value => value, get(resume) => resume(|n: i64| n), } }",
        ),
        (
            "invalid-host-capability.ves",
            "effect Clock { fn now_ns() -> u64; } fn main() -> u64 eff [Clock] { Clock::now_ns() }",
        ),
    ] {
        let path = scratch.join(name);
        std::fs::write(&path, source).unwrap();
        files.push(path);
    }
    // Keep each function short while reaching the default limit of 4096 instances.
    let mut source = String::from("fn main() {\n");
    for group in 0..128 {
        source.push_str(&format!("group{group}();\n"));
    }
    source.push_str("}\n");
    for group in 0..128 {
        source.push_str(&format!("fn group{group}() {{\n"));
        for leaf in 0..32 {
            source.push_str(&format!("leaf{group}_{leaf}();\n"));
        }
        source.push_str("}\n");
        for leaf in 0..32 {
            source.push_str(&format!("fn leaf{group}_{leaf}() {{}}\n"));
        }
    }
    let path = scratch.join("reachable-function-limit.ves");
    std::fs::write(&path, source).unwrap();
    files.push(path);
    let (mut runs, mut built, mut in_vesper, mut extensions, mut ties) = (0, 0, 0, 0, 0);
    let mut evaluator_runs = 0;
    let (mut rust_time, mut vesper_time) = (Duration::ZERO, Duration::ZERO);
    let mut strict_rust_runs = 0;
    let (mut strict_rust_time, mut strict_vesper_time) = (Duration::ZERO, Duration::ZERO);
    let mut mismatches = vec![];
    for (i, input) in files.iter().enumerate() {
        let relative = input
            .strip_prefix(&root)
            .unwrap_or(input)
            .to_string_lossy()
            .replace('\\', "/");
        for no_opt in [false, true] {
            runs += 1;
            let tag = format!("{relative}{}", if no_opt { " --no-opt" } else { "" });
            let standalone = || wasm_run(&default, &scratch, "d.wasm", input, no_opt, &[]);
            let rust_pass = || {
                (!rust_reference_only).then(|| {
                    wasm_run(
                        &hybrid,
                        &scratch,
                        "r.wasm",
                        input,
                        no_opt,
                        &[("VESPER_HYBRID_DRIVER_WASM", "0")],
                    )
                })
            };
            let driver = || {
                wasm_run(
                    &hybrid,
                    &scratch,
                    "v.wasm",
                    input,
                    no_opt,
                    &[("VESPER_HYBRID_STATS", "1")],
                )
            };
            // Reverse the order so the Vesper driver alternates between
            // running before and after each reference.
            let (d, v, r) = if (i + usize::from(no_opt)) % 2 == 0 {
                (standalone(), driver(), rust_pass())
            } else {
                let (r, v, d) = (rust_pass(), driver(), standalone());
                (d, v, r)
            };
            if input.starts_with(&root)
                || v.output.status.success()
                || relative.ends_with("-inout-effect-argument.ves")
                || relative.ends_with("/generic-effect-handler.ves")
                || relative.ends_with("/unit-export.ves")
                || relative.ends_with("/tuple-unit-parameter.ves")
                || relative.ends_with("/tuple-unit-export.ves")
                || relative.ends_with("/never-export.ves")
                || relative.ends_with("/reachable-function-limit.ves")
                || relative.ends_with("/float32-export.ves")
                || relative.ends_with("/str-export.ves")
                || relative.ends_with("/flat-entry-params.ves")
                || relative.ends_with("/generic-empty-export.ves")
                || relative.ends_with("/function-export.ves")
                || relative.ends_with("/slice-export.ves")
                || relative.ends_with("/colliding-wit-fields.ves")
            {
                let stats = String::from_utf8_lossy(&v.output.stderr);
                assert!(
                    stats.lines().any(|line| line.starts_with(WASM_STATS_PREFIX)
                        && line.ends_with(WASM_STATS_NO_FALLBACK)),
                    "{tag}: Wasm driver used the Rust fallback: {stats}"
                );
            }
            let (n, stderr) = stat(&v.output.stderr, WASM_STATS_PREFIX, WASM_STATS_COMPONENTS);
            in_vesper += n;
            built += u64::from(v.written.is_some());
            let v = WasmRun {
                output: Output { stderr, ..v.output },
                ..v
            };
            if let Some(r) = r {
                rust_time += r.time;
                vesper_time += v.time;
                let diff = wasm_diff(&r, &v);
                if !diff.is_empty() {
                    mismatches.push(format!(
                        "{tag}: driver vs Rust pass: {} (Rust pass {:?}, driver {:?})",
                        diff.join(", "),
                        String::from_utf8_lossy(&r.output.stderr),
                        String::from_utf8_lossy(&v.output.stderr),
                    ));
                }
            }
            let diff = wasm_diff(&d, &v);
            let region = WASM_REGION_EVALUATOR_CASES
                .iter()
                .find(|&&(path, _)| path == relative);
            if let Some(&(_, fault)) = region {
                check_wasm_execution(&default, input, &v, fault, &tag);
                evaluator_runs += 1;
                if diff == ["component bytes"] {
                    continue;
                }
            }
            if matches!(
                relative.as_str(),
                "tests/fixtures/capability_effects/more/accept/bit_intrinsics.ves"
                    | "tests/fixtures/capability_effects/more/accept/secret_ops.ves"
                    | "tests/fixtures/loops/control.ves"
                    | "tests/fixtures/strings/text.ves"
                    | "tests/fixtures/wide_literals.ves"
            ) {
                check_wasm_execution(&default, input, &v, None, &tag);
                evaluator_runs += 1;
            }
            if diff.is_empty() {
                if input.starts_with(&root)
                    && region.is_none()
                    && d.output.status.success()
                    && d.written.is_some()
                {
                    strict_rust_runs += 1;
                    strict_rust_time += d.time;
                    strict_vesper_time += v.time;
                }
                continue;
            }
            let d_err = String::from_utf8_lossy(&d.output.stderr);
            let refused = !d.output.status.success()
                && (d_err.contains(": unsupported Operation")
                    || d_err.contains(": unsupported IntegerWidth")
                    || d_err.contains(": unsupported Float32")
                    || (relative == "tests/fixtures/wide_literals.ves"
                        && d_err.trim_end()
                            == concat!(
                                "vesper: wasm32-wasip2: invalid input: literal ",
                                "340282366920938463463374607431768211455 does not fit u128"
                            )));
            if refused && v.output.status.success() {
                extensions += 1;
            } else if !no_opt
                && OPTIMIZE_EQUAL_COST_TIES.contains(&relative.as_str())
                && diff == ["component bytes"]
            {
                ties += 1;
            } else {
                mismatches.push(format!(
                    "{tag}: driver vs default compiler: {} (default {d_err:?}, driver {:?})",
                    diff.join(", "),
                    String::from_utf8_lossy(&v.output.stderr),
                ));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    let legacy_timing = if rust_time.is_zero() {
        String::new()
    } else {
        format!(
            "Rust pass {:.2} s, Vesper driver {:.2} s ({:.3}x); ",
            rust_time.as_secs_f64(),
            vesper_time.as_secs_f64(),
            vesper_time.as_secs_f64() / rust_time.as_secs_f64(),
        )
    };
    eprintln!(
        "wasm build differential: {} programs, {runs} runs, {built} components, {in_vesper} built in the Vesper driver; \
         vs default: {extensions} port extensions, {ties} optimizer ties, {evaluator_runs} executions checked against the evaluator; \
         {legacy_timing}{} differ",
        files.len(),
        mismatches.len()
    );
    if !strict_rust_time.is_zero() {
        eprintln!(
            "wasm standalone Rust reference: {strict_rust_runs} byte-identical successful corpus runs; \
             Rust {:.2} s, Vesper {:.2} s ({:.3}x)",
            strict_rust_time.as_secs_f64(),
            strict_vesper_time.as_secs_f64(),
            strict_vesper_time.as_secs_f64() / strict_rust_time.as_secs_f64(),
        );
    }
    assert!(
        mismatches.is_empty(),
        "the Vesper wasm build differs on {} runs:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
    assert!(in_vesper > 0, "no wasm build ran in the Vesper driver");
    if rust_reference_only {
        assert!(
            strict_rust_runs > 0,
            "the standalone Rust reference matched no successful corpus build"
        );
    }
}

/// One `vesper build --target bpf` run in `scratch`: `-o <scratch>/<name>`
/// unless `name` is empty (the default output, `input` with `.o`).
fn ebpf_run(
    compiler: &Path,
    scratch: &Path,
    name: &str,
    input: &Path,
    entry: &str,
    env: &[(&str, &str)],
) -> WasmRun {
    let out = if name.is_empty() {
        input.with_extension("o")
    } else {
        scratch.join(name)
    };
    let _ = std::fs::remove_file(&out);
    let mut c = Command::new(compiler);
    c.current_dir(scratch)
        .env_remove("VESPER_HYBRID_STATS")
        .args(["build", "--target", "bpf", "--entry", entry]);
    if !name.is_empty() {
        c.arg("-o").arg(&out);
    }
    c.arg(input);
    for (k, v) in env {
        c.env(k, v);
    }
    let start = Instant::now();
    let output = c.output().unwrap();
    let time = start.elapsed();
    let written = std::fs::read(&out).ok();
    let _ = std::fs::remove_file(&out);
    WasmRun {
        output,
        written,
        time,
        out,
    }
}

/// `vesper build --target bpf` (#1895): the session parses, checks and
/// encodes the source, and @vesper/ebpf-backend compiles it, verifies it
/// with the @vesper/ebpf verifier and writes the ELF object in the Vesper
/// driver. Over the eBPF fixtures with every function as the entry (and
/// the default output path), truncated fixtures and every corpus program
/// with a `main` (every `VESPER_EBPF_STRIDE`th under Bazel), the hybrid
/// agrees byte for byte with the standalone Rust compiler on exit status,
/// stdout, stderr, and object bytes.
#[test]
fn ebpf_build_matches_the_rust_pass() {
    let root = repository();
    let default = default_compiler();
    let hybrid = hybrid();
    let stride: usize = std::env::var("VESPER_EBPF_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .max(1);
    let scratch = std::env::temp_dir().join(format!("vesper-hybrid-ebpf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    // (input, entry, default output)
    let mut cases: Vec<(PathBuf, String, bool)> = vec![];
    let mut fixtures = vec![];
    ves_files(&root.join("tests/fixtures/ebpf_backend"), &mut fixtures);
    for (i, f) in fixtures.iter().enumerate() {
        let text = std::fs::read_to_string(f).unwrap();
        let copy = scratch.join(format!("fixture{i}.ves"));
        std::fs::write(&copy, &text).unwrap();
        cases.push((copy.clone(), "main".into(), true));
        if f.file_name().is_some_and(|name| name == "firewall.ves") {
            let out_of_range_line = scratch.join("btf-line-column.ves");
            let mut source = String::new();
            for line in text.lines() {
                if line.contains("Packet::load_u8") {
                    source.push_str(&" ".repeat(1100));
                }
                source.push_str(line);
                source.push('\n');
            }
            std::fs::write(&out_of_range_line, source).unwrap();
            cases.push((out_of_range_line, "main".into(), false));
        }
        for line in text.lines() {
            let Some(rest) = line.trim_start().strip_prefix("fn ") else {
                continue;
            };
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            cases.push((copy.clone(), name, false));
        }
        // Truncated sources exercise the parse and check diagnostic text.
        for cut in [text.len() / 3, text.len() / 2, text.len() * 9 / 10] {
            let mut cut = cut;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            let t = scratch.join(format!("fixture{i}-cut{cut}.ves"));
            std::fs::write(&t, &text[..cut]).unwrap();
            cases.push((t, "main".into(), false));
        }
    }
    let unbounded = scratch.join("unbounded.ves");
    std::fs::write(
        &unbounded,
        "copy enum XdpAction { Aborted, Drop, Pass, Tx, Redirect }
         fn spin(i: u32) -> u32 { if i == 4294967295 { i } else { spin(wrapping_add(i, 0)) } }
         fn main() -> XdpAction { if spin(0) == 0 { XdpAction::Pass } else { XdpAction::Drop } }",
    )
    .unwrap();
    cases.push((unbounded, "main".into(), false));
    let wide = scratch.join("unused-wide-literal.ves");
    std::fs::write(
        &wide,
        "copy enum XdpAction { Aborted, Drop, Pass, Tx, Redirect }
         fn unused() -> i64 { let wide = 18446744073709551616; 0 }
         fn main() -> XdpAction { XdpAction::Pass }",
    )
    .unwrap();
    cases.push((wide, "main".into(), false));
    let mut corpus = vec![];
    for dir in ["bootstrap/corpus", "examples", "tests/fixtures"] {
        ves_files(&root.join(dir), &mut corpus);
    }
    for f in corpus
        .into_iter()
        .filter(|p| !p.starts_with(root.join("tests/fixtures/ebpf_backend")))
        .filter(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains("fn main")))
        .step_by(stride)
    {
        cases.push((f, "main".into(), false));
    }
    let (mut objects, mut in_vesper) = (0, 0);
    let (mut rust_time, mut vesper_time) = (Duration::ZERO, Duration::ZERO);
    let mut mismatches = vec![];
    for (i, (input, entry, default_out)) in cases.iter().enumerate() {
        let name = |tag: &str| {
            if *default_out {
                String::new()
            } else {
                format!("{tag}.o")
            }
        };
        let tag = format!("{} --entry {entry}", input.display());
        let rust_pass = || ebpf_run(&default, &scratch, &name("r"), input, entry, &[]);
        let driver = || {
            ebpf_run(
                &hybrid,
                &scratch,
                &name("v"),
                input,
                entry,
                &[("VESPER_HYBRID_STATS", "1")],
            )
        };
        // ABBA: alternate which compiler runs first.
        let (r, v) = if i % 2 == 0 {
            let r = rust_pass();
            (r, driver())
        } else {
            let v = driver();
            (rust_pass(), v)
        };
        rust_time += r.time;
        vesper_time += v.time;
        let (n, stderr) = stat(
            &v.output.stderr,
            "vesper-hybrid: driver built ",
            " eBPF objects ",
        );
        in_vesper += n;
        objects += u64::from(v.written.is_some());
        let v = WasmRun {
            output: Output { stderr, ..v.output },
            ..v
        };
        let diff = wasm_diff(&r, &v);
        if !diff.is_empty() {
            mismatches.push(format!(
                "{tag}: driver vs Rust: {} (Rust {:?} {:?}, driver {:?} {:?})",
                diff.join(", "),
                String::from_utf8_lossy(&r.output.stdout),
                String::from_utf8_lossy(&r.output.stderr),
                String::from_utf8_lossy(&v.output.stdout),
                String::from_utf8_lossy(&v.output.stderr),
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!(
        "eBPF build differential: {} runs, {objects} objects, {in_vesper} built in the Vesper driver; \
         Rust pass {:.2} s, Vesper driver {:.2} s ({:.3}x); {} differ",
        cases.len(),
        rust_time.as_secs_f64(),
        vesper_time.as_secs_f64(),
        vesper_time.as_secs_f64() / rust_time.as_secs_f64(),
        mismatches.len()
    );
    assert!(
        mismatches.is_empty(),
        "the Vesper eBPF build differs on {} runs:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
    assert!(in_vesper > 0, "no eBPF build ran in the Vesper driver");
    assert_eq!(in_vesper, objects, "every object must be written by Vesper");
}
