//! Driver edge cases that crates/vesper-hybrid/tests held as differentials
//! against the Rust compiler (#6802, slice H3b of #6798), written as plain
//! expectations so they outlive it: the output-path and write errors of
//! `build --target wasm32-wasip2`, the refusals the wasm backend prints, the
//! write error of `emit`, a full stdout, `fmt` and `verify` usage text, and
//! how `vesper <tool>` finds a `vesper-<tool>` program. Every expectation is
//! what the Rust compiler printed when the hybrid's tests compared against
//! it, so the Stage 2 vesper under test keeps the same behavior.
//!
//! The broader corpus differentials (`check`, `emit`, package load, library
//! builds) are covered by crates/vesper-stage2-gate/tests/cli_front.rs and
//! the stage 2 builder; tests/tool_dispatch.rs holds the rest of the
//! routing cases.
mod support;

use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

/// The component target.
const WASM_TARGET: &str = "wasm32-wasip2";
/// The prefix of every wasm backend refusal.
const WASM_REFUSAL_PREFIX: &str = "vesper: wasm32-wasip2: ";
/// Exit status of a refused build.
const REFUSED: i32 = 1;
/// The program every path-error probe builds.
const MAIN_SOURCE: &str = "fn main() -> i64 { 42 }";
/// The name of the temporary file the compiler stages an output in, up to
/// the process id (`atomic_file`, `@vesper-std/fs::replace_compiler_output`).
const STAGE_PREFIX: &str = ".vesper-tmp-";
/// The staging counter of the first output.
const FIRST_STAGE_INDEX: u32 = 0;
/// Layers of the nested-struct export: the leaf scalar counts toward the WIT
/// type depth, so the deepest accepted entry is `Layer30`.
const NESTED_LAYERS: u32 = 32;
const DEEPEST_ACCEPTED_LAYER: u32 = 30;
const FIRST_REFUSED_LAYER: u32 = 31;
/// The branches that push a function past the wasm backend's block limit.
const BLOCK_LIMIT_BRANCHES: usize = 1400;
/// The backend's limit, as the diagnostic prints it.
const BLOCK_LIMIT: u32 = 4096;
/// A full device, where every write fails with ENOSPC.
#[cfg(target_os = "linux")]
const FULL_DEVICE: &str = "/dev/full";
/// The message ENOSPC prints.
#[cfg(target_os = "linux")]
const NO_SPACE: &str = "No space left on device";
/// The usage line of `vesper fmt --help` and `vesper verify --help`.
const FMT_USAGE: &str = "Usage: vesper fmt [PATH...] [--recovery | --proof-comments]";
const VERIFY_USAGE: &str = "Usage: vesper verify SOURCE_OR_PACKAGE";

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vesper-driver-edges-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn vesper_in(dir: &Path) -> Command {
    let mut command = support::command(&support::vesper_path());
    command.current_dir(dir);
    command
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn wasm_build(dir: &Path, output: &Path, input: &Path, no_opt: bool) -> Output {
    let mut command = vesper_in(dir);
    command
        .args(["build", "--target", WASM_TARGET, "-o"])
        .arg(output);
    if no_opt {
        command.arg("--no-opt");
    }
    command.arg(input).output().unwrap()
}

/// The sorted names directly under `dir`.
fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

/// An output path that is not a file leaves the tree alone and fails with
/// the compiler's error: no component, no temporary file, the directory that
/// was in the way untouched.
#[cfg(unix)]
#[test]
fn wasm_output_paths_that_name_no_file_fail_without_a_trace() {
    const KEEP: &str = "preserve me";
    let scratch = Scratch::new("wasm-output-path");
    let input = scratch.write("main.ves", MAIN_SOURCE);
    let occupied = scratch.0.join("occupied");
    fs::create_dir(&occupied).unwrap();
    let marker = occupied.join("keep");
    fs::write(&marker, KEEP).unwrap();
    for path in ["", ".", "..", "/", "child/..", "occupied"] {
        let output = wasm_build(&scratch.0, Path::new(path), &input, false);
        assert_eq!(output.status.code(), Some(REFUSED), "{path:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{path:?}: {output:?}");
        assert!(
            stderr(&output).starts_with("vesper: "),
            "{path:?}: {output:?}"
        );
        assert_eq!(fs::read_to_string(&marker).unwrap(), KEEP, "{path:?}");
        assert_eq!(names(&scratch.0), ["main.ves", "occupied"], "{path:?}");
    }
}

/// A missing parent directory fails opening the staged temporary, and the
/// error names that file, next to the requested output.
#[cfg(unix)]
#[test]
fn wasm_output_in_a_missing_directory_names_the_staged_file() {
    const OUTPUT: &str = "missing//./out.wasm";
    let scratch = Scratch::new("wasm-temporary");
    let input = scratch.write("main.ves", MAIN_SOURCE);
    let child = vesper_in(&scratch.0)
        .args(["build", "--target", WASM_TARGET, "-o", OUTPUT])
        .arg(&input)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let staged = format!("missing/{STAGE_PREFIX}{}-{FIRST_STAGE_INDEX}", child.id());
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(REFUSED), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(stderr(&output).contains(&staged), "{staged}: {output:?}");
    assert_eq!(names(&scratch.0), ["main.ves"]);
}

fn assert_refusal(dir: &Path, input: &Path, no_opt: bool) -> String {
    let out = dir.join("out.wasm");
    let output = wasm_build(dir, &out, input, no_opt);
    assert_eq!(output.status.code(), Some(REFUSED), "{output:?}");
    assert!(!out.exists(), "a refused build wrote its component");
    stderr(&output)
}

/// Exported types nested past the WIT depth limit, and `Unit` inside an
/// exported aggregate, are refused with the type that ends the walk; a nest
/// exactly at the depth limit builds.
#[test]
fn wasm_refuses_deep_and_unit_exports() {
    let scratch = Scratch::new("wasm-export-depth");
    // The leaf scalar counts toward the WIT type depth.
    let mut nested = String::from("struct Layer0 { leaf: u64 }\n");
    for level in 1..NESTED_LAYERS {
        writeln!(nested, "struct Layer{level} {{ next: Layer{} }}", level - 1).unwrap();
    }
    let cases = [
        (
            format!("{nested}fn main(x: Layer{DEEPEST_ACCEPTED_LAYER}) -> u64 {{ 42 }}"),
            None,
        ),
        (
            format!("{nested}fn main(x: Layer{FIRST_REFUSED_LAYER}) -> u64 {{ 42 }}"),
            Some("recursive or too deeply nested type u64"),
        ),
        (
            "fn main(a: (Unit, u64)) -> u64 { 42 }".to_owned(),
            Some("Unit inside an exported aggregate"),
        ),
    ];
    for (source, refusal) in cases {
        let input = scratch.write("main.ves", &source);
        for no_opt in [false, true] {
            expect_export(&scratch.0, &input, no_opt, refusal, &source);
        }
    }
}

/// A recursive exported type is refused with its name, alone and next to a
/// `Unit` aggregate.
#[test]
fn wasm_refuses_recursive_exports() {
    let scratch = Scratch::new("wasm-export-recursive");
    let recursive = "struct Node { next: Option[Box[Node]] }\n";
    let cases = [
        (
            format!("{recursive}fn main(x: Option[Node]) -> u64 {{ 42 }}"),
            "recursive or too deeply nested type Node",
        ),
        (
            format!("{recursive}fn main(a: (Unit, u64), b: Option[Node]) -> u64 {{ 42 }}"),
            "Unit inside an exported aggregate",
        ),
    ];
    for (source, refusal) in cases {
        let input = scratch.write("main.ves", &source);
        for no_opt in [false, true] {
            expect_export(&scratch.0, &input, no_opt, Some(refusal), &source);
        }
    }
}

/// Builds `input` for wasm and checks it either builds (`None`) or is
/// refused with the export type refusal `refusal`.
fn expect_export(dir: &Path, input: &Path, no_opt: bool, refusal: Option<&str>, source: &str) {
    match refusal {
        Some(refusal) => {
            let text = assert_refusal(dir, input, no_opt);
            assert_eq!(
                text.lines().next().unwrap(),
                format!("{WASM_REFUSAL_PREFIX}unsupported ExportType: {refusal}"),
                "{source}"
            );
        }
        None => {
            let out = dir.join("out.wasm");
            let output = wasm_build(dir, &out, input, no_opt);
            assert!(output.status.success(), "{source}: {output:?}");
            assert!(out.is_file());
            fs::remove_file(out).unwrap();
        }
    }
}

/// Names that collapse to the same WIT name, empty variants and duplicate
/// cases are refused by the component encoder with its own message, and a
/// first-class continuation by the lowering.
#[test]
fn wasm_refuses_what_wit_cannot_name() {
    /// A refusal printed whole, or one that only starts with the message.
    enum Refusal {
        Wit(&'static str),
        Lowering(&'static str),
    }
    let scratch = Scratch::new("wasm-wit");
    let cases = [
        (
            "fn main(foo_bar: u64, foo__bar: u64) -> u64 { wrapping_add(foo_bar, foo__bar) }",
            Refusal::Wit("encoding: program WIT: param `foo-bar` is defined more than once"),
        ),
        (
            "enum Example { CaseA, Case_A }
             enum Empty {}
             struct FooBar { x: u64 }
             struct Foo_Bar { y: u64 }
             fn main(e: Example, z: Empty, a: FooBar, b: Foo_Bar) -> u64 { wrapping_add(a.x, b.y) }",
            Refusal::Wit("encoding: program WIT: name `foo-bar` is defined more than once"),
        ),
        (
            "enum Empty {}
             fn main(x: Empty, foo_bar: u64, foo__bar: u64) -> u64 { 42 }",
            Refusal::Wit("encoding: program WIT: empty variant"),
        ),
        (
            "enum Example { FooBar, Foo_Bar }
             fn main(a: Example, foo_bar: u64, foo__bar: u64) -> u64 { 42 }",
            Refusal::Wit("encoding: program WIT: duplicate case `foo-bar`"),
        ),
        (
            "struct Main { n: u64 } fn main(x: Main) -> u64 { x.n }",
            Refusal::Wit("encoding: program WIT: duplicate name `main`"),
        ),
        (
            "linear effect Ask { fn ask() -> i64; }
             fn main(foo_bar: u64, foo__bar: u64) -> i64 {
                 handle Ask in { Ask::ask() } with {
                     return x => x,
                     ask(k) => { let j = k; j(7) },
                 }
             }",
            Refusal::Lowering("unsupported FirstClassContinuation in "),
        ),
    ];
    for (source, refusal) in cases {
        let input = scratch.write("main.ves", source);
        for no_opt in [false, true] {
            let text = assert_refusal(&scratch.0, &input, no_opt);
            let detail = text.strip_prefix(WASM_REFUSAL_PREFIX).unwrap_or_else(|| {
                panic!("{source}: not a wasm refusal: {text}");
            });
            match &refusal {
                Refusal::Wit(message) => assert_eq!(detail.trim_end(), *message, "{source}"),
                Refusal::Lowering(message) => {
                    assert!(detail.starts_with(message), "{source}: {text}");
                }
            }
        }
    }
}

/// A function past the backend's block limit is refused by name, whether it
/// is the entry or an earlier function.
#[test]
fn wasm_refuses_a_function_past_the_block_limit() {
    let scratch = Scratch::new("wasm-block-limit");
    let branches = "if x { n = wrapping_add(n, 1); }\n".repeat(BLOCK_LIMIT_BRANCHES);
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
    for (source, function) in [(entry_limit, "main"), (earlier_operation, "large")] {
        let input = scratch.write("main.ves", &source);
        // The unoptimized graph reaches the bound without timing the
        // optimizer on a deliberately oversized function.
        let text = assert_refusal(&scratch.0, &input, true);
        assert_eq!(
            text.lines().next().unwrap(),
            format!("{WASM_REFUSAL_PREFIX}limit: {function}: more than {BLOCK_LIMIT} blocks")
        );
    }
}

/// An object written over a directory fails (exit 1, nothing written); written
/// to a file it is an ELF object. Rust prints the OS error, `Is a directory`;
/// Stage 2 names the output and says it could not write the object.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn emit_object_reports_write_errors_and_writes_an_object() {
    const ELF_MAGIC: &[u8] = b"\x7fELF";
    let scratch = Scratch::new("emit-object");
    let input = scratch.write("main.ves", MAIN_SOURCE);
    let object = scratch.0.join("main.o");
    let emit = |path: &Path| {
        vesper_in(&scratch.0)
            .args(["emit", "--emit", "object", "-o"])
            .arg(path)
            .arg(&input)
            .output()
            .unwrap()
    };
    let written = emit(&object);
    assert!(written.status.success(), "{written:?}");
    assert!(fs::read(&object).unwrap().starts_with(ELF_MAGIC));
    let failed = emit(&scratch.0);
    assert_eq!(failed.status.code(), Some(REFUSED), "{failed:?}");
    assert!(failed.stdout.is_empty(), "{failed:?}");
    assert!(stderr(&failed).starts_with("vesper: "), "{failed:?}");
    assert!(scratch.0.join("main.o").is_file() && scratch.0.is_dir());
}

/// A failing stdout fails `emit --emit cst` with exit 1 and the write error.
#[cfg(target_os = "linux")]
#[test]
fn emit_cst_to_a_full_stdout_fails() {
    let full = fs::File::create(FULL_DEVICE).expect("open /dev/full");
    let output = Command::new(support::vesper_path())
        .current_dir(support::repo_root())
        .args(["emit", "--emit", "cst", "examples/counter.ves"])
        .stdout(full)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(REFUSED), "{output:?}");
    assert!(stderr(&output).contains(NO_SPACE), "{output:?}");
}

/// The text commands fail when their output cannot be written: no silent
/// success on a full stdout. (Rust panics with exit 101 and the OS error;
/// Stage 2 exits 101 without a message.)
#[cfg(target_os = "linux")]
#[test]
fn text_commands_to_a_full_stdout_fail() {
    for args in [&[][..], &["--help"], &["--version"], &["-V"]] {
        let full = fs::File::create(FULL_DEVICE).expect("open /dev/full");
        let output = Command::new(support::vesper_path())
            .current_dir(std::env::temp_dir())
            .env("RUST_BACKTRACE", "0")
            .args(args)
            .stdout(full)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}: {output:?}");
    }
}

fn run_in_scratch(args: &[&str]) -> (Option<i32>, String, String) {
    let scratch = Scratch::new("usage");
    let output = vesper_in(&scratch.0).args(args).output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr(&output),
    )
}

/// `fmt --help` names `--proof-comments`, the mode a formatter that checks
/// proof comments has.
#[test]
fn fmt_help_lists_proof_comments() {
    for flag in ["--help", "-h"] {
        let (status, stdout, stderr) = run_in_scratch(&["fmt", flag]);
        assert_eq!(status, Some(0), "{stderr}");
        assert!(stdout.starts_with(FMT_USAGE), "{stdout}");
        assert!(stdout.contains("Proof-comment mode formats"), "{stdout}");
    }
}

/// `verify` without `--format` or `--extract-lean` runs the native verifier;
/// its help names the extraction mode and a bare call asks for a source.
#[test]
fn verify_default_mode_asks_for_a_source() {
    for flag in ["--help", "-h"] {
        let (status, stdout, stderr) = run_in_scratch(&["verify", flag]);
        assert_eq!(status, Some(0), "{stderr}");
        assert!(stdout.starts_with(VERIFY_USAGE), "{stdout}");
        assert!(
            stdout.contains("--extract-lean (alias --extract)"),
            "{stdout}"
        );
    }
    for args in [&["verify"][..], &["verify", "--json"]] {
        let (status, stdout, stderr) = run_in_scratch(args);
        assert_eq!(status, Some(REFUSED));
        assert_eq!(stdout, "");
        assert_eq!(stderr, "vesper: verify requires a source file\n");
    }
}

/// The system programs the routing tests copy in as `vesper-<tool>`: real
/// binaries (no scripts), one that prints its arguments and one that fails.
#[cfg(target_os = "linux")]
const ECHO_PROGRAM: &str = "/bin/echo";
#[cfg(target_os = "linux")]
const FALSE_PROGRAM: &str = "/bin/false";
/// File modes of a staged tool.
#[cfg(target_os = "linux")]
const MODE_EXECUTABLE: u32 = 0o755;
#[cfg(target_os = "linux")]
const MODE_OWNER_ONLY: u32 = 0o700;
#[cfg(target_os = "linux")]
const MODE_NOT_EXECUTABLE: u32 = 0o644;
/// The error of a command no tool answers.
#[cfg(target_os = "linux")]
fn unknown_command(name: &str) -> String {
    format!("vesper: unknown command '{name}'; see --help\n")
}

#[cfg(target_os = "linux")]
fn stage_program(from: impl AsRef<Path>, to: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    fs::copy(from, to).unwrap();
    fs::set_permissions(to, fs::Permissions::from_mode(mode)).unwrap();
}

/// `vesper <name> ...` with `PATH` set (or removed), started in `cwd`.
#[cfg(target_os = "linux")]
fn route(
    vesper: &Path,
    cwd: &Path,
    path: Option<&std::ffi::OsStr>,
    args: &[std::ffi::OsString],
) -> Output {
    let mut command = Command::new(vesper);
    command.current_dir(cwd).args(args);
    match path {
        Some(path) => command.env("PATH", path),
        None => command.env_remove("PATH"),
    };
    command.output().unwrap()
}

/// Where `vesper <tool>` looks for `vesper-<tool>`: beside the executable,
/// then at `<bin>/../crates/vesper-tools/bin` (Bazel's tree), then each
/// `PATH` entry in order, skipping files without an execute bit; the entry
/// spellings (trailing slash, empty entries, a relative entry) all work.
#[cfg(target_os = "linux")]
#[test]
fn tool_lookup_goes_beside_then_bazel_then_path() {
    use std::ffi::OsString;
    let scratch = Scratch::new("routing");
    let root = &scratch.0;
    let vesper = root.join("beside/vesper");
    stage_program(support::vesper_path(), &vesper, MODE_EXECUTABLE);
    let bazel = root.join("bazel/bin/vesper");
    stage_program(support::vesper_path(), &bazel, MODE_EXECUTABLE);
    let (path1, path2, run) = (root.join("path1"), root.join("path2"), root.join("run"));
    fs::create_dir_all(&run).unwrap();
    // Beside the executable wins over the same name on PATH.
    stage_program(
        ECHO_PROGRAM,
        &root.join("beside/vesper-extra"),
        MODE_EXECUTABLE,
    );
    stage_program(FALSE_PROGRAM, &path2.join("vesper-extra"), MODE_EXECUTABLE);
    // The Bazel tree.
    stage_program(
        ECHO_PROGRAM,
        &root.join("bazel/crates/vesper-tools/bin/vesper-graft"),
        MODE_EXECUTABLE,
    );
    stage_program(ECHO_PROGRAM, &path1.join("vesper-mytool"), MODE_EXECUTABLE);
    stage_program(
        ECHO_PROGRAM,
        &path1.join("vesper-ownerexec"),
        MODE_OWNER_ONLY,
    );
    // A file without an execute bit does not shadow a later entry.
    stage_program(
        ECHO_PROGRAM,
        &path1.join("vesper-shadow"),
        MODE_NOT_EXECUTABLE,
    );
    stage_program(FALSE_PROGRAM, &path2.join("vesper-shadow"), MODE_EXECUTABLE);
    stage_program(
        ECHO_PROGRAM,
        &path2.join("vesper-pathtool"),
        MODE_EXECUTABLE,
    );
    fs::create_dir_all(path1.join("vesper-dir")).unwrap();
    let args = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
    let join = |dirs: &[&Path]| std::env::join_paths(dirs).unwrap();

    let out = route(&vesper, &run, None, &args(&["extra", "from", "beside"]));
    assert_eq!(out.stdout, b"from beside\n");
    assert!(out.status.success());
    let out = route(&bazel, &run, None, &args(&["graft", "bazel", "tree"]));
    assert_eq!(out.stdout, b"bazel tree\n");
    assert!(out.status.success());

    // Without a tool anywhere, `PATH` unset or empty names the command.
    for path in [None, Some(OsString::new())] {
        let out = route(&vesper, &run, path.as_deref(), &args(&["mytool"]));
        assert_eq!(out.status.code(), Some(REFUSED), "{path:?}");
        assert_eq!(stderr(&out), unknown_command("mytool"), "{path:?}");
        assert!(out.stdout.is_empty());
    }

    let mut trailing = path1.clone().into_os_string();
    trailing.push("/");
    let mut lead = OsString::from(":");
    lead.push(join(&[&path1, &path2]));
    let mut gap = join(&[&path1]);
    gap.push("::");
    gap.push(&path2);
    let paths = [
        join(&[&path1, &path2]),
        join(&[Path::new(&trailing), &path2]),
        lead,
        gap,
        OsString::from("../path1:../path2"),
    ];
    for path in &paths {
        let out = route(
            &vesper,
            &run,
            Some(path),
            &args(&["mytool", "a b", "", "-x"]),
        );
        assert_eq!(out.stdout, b"a b  -x\n", "PATH {path:?}: {out:?}");
        assert!(out.status.success(), "PATH {path:?}: {out:?}");
        // The owner-only tool runs for its owner.
        let out = route(&vesper, &run, Some(path), &args(&["ownerexec", "owner"]));
        assert_eq!(out.stdout, b"owner\n", "PATH {path:?}: {out:?}");
        // The non-executable `path1` file is skipped for `path2`'s.
        let out = route(&vesper, &run, Some(path), &args(&["shadow"]));
        assert_eq!(out.status.code(), Some(REFUSED), "PATH {path:?}: {out:?}");
        assert!(out.stdout.is_empty() && out.stderr.is_empty());
        let out = route(&vesper, &run, Some(path), &args(&["pathtool", "later"]));
        assert_eq!(out.stdout, b"later\n", "PATH {path:?}: {out:?}");
    }
    // A directory named like a tool is not one.
    let both = join(&[&path1, &path2]);
    let out = route(&vesper, &run, Some(&both), &args(&["dir"]));
    assert_eq!(out.status.code(), Some(REFUSED));
    assert_eq!(stderr(&out), unknown_command("dir"));
    // A name that is not a tool name never looks at `PATH`.
    for name in ["", "bad$name", "bad name", "a/b", "../path1/vesper-mytool"] {
        let out = route(&vesper, &run, Some(&both), &args(&[name]));
        assert_eq!(out.status.code(), Some(REFUSED), "{name:?}");
        assert_eq!(stderr(&out), unknown_command(name), "{name:?}");
    }
}

/// A tool's arguments pass through byte for byte, even when they are not
/// UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn tool_arguments_that_are_not_utf8_pass_through() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    const NOT_UTF8: [u8; 3] = [0xc3, 0x28, b'a'];
    let scratch = Scratch::new("routing-bytes");
    let vesper = scratch.0.join("beside/vesper");
    stage_program(support::vesper_path(), &vesper, MODE_EXECUTABLE);
    stage_program(
        ECHO_PROGRAM,
        &scratch.0.join("beside/vesper-bytes"),
        MODE_EXECUTABLE,
    );
    let args = vec![
        OsString::from("bytes"),
        OsString::from_vec(NOT_UTF8.to_vec()),
    ];
    let out = route(&vesper, &scratch.0, None, &args);
    let mut expected = NOT_UTF8.to_vec();
    expected.push(b'\n');
    assert_eq!(out.stdout, expected);
    assert!(out.status.success());
}

/// What `vesper fmt <args>` does in the fixture: its exit status, streams and
/// the files it left changed (`+` for a rewritten file).
#[cfg(target_os = "linux")]
struct FmtCase {
    args: &'static [&'static str],
    code: i32,
    stdout: &'static str,
    stderr: &'static str,
    rewritten: &'static [&'static str],
}

/// The parser's source byte budget, which `fmt` refuses a source over.
#[cfg(target_os = "linux")]
const FMT_MAX_SOURCE_BYTES: usize = 256 * 1024;
/// A source that needs formatting, and its formatted form.
#[cfg(target_os = "linux")]
const MESSY: &[u8] = b"fn main() -> i64 {   1 }\n";
#[cfg(target_os = "linux")]
const CANONICAL: &[u8] = b"fn main() -> i64 {\n    1\n}\n";

/// The `vesper fmt` fixture: canonical, noncanonical, damaged, oversized and
/// non-UTF-8 sources, skipped and symlinked directories, and on Unix names
/// JSON must escape and a name that is not UTF-8.
#[cfg(target_os = "linux")]
fn fmt_fixture(dir: &Path) {
    let write = |rel: &str, bytes: &[u8]| {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    };
    write("a.ves", MESSY);
    write("b.ves", CANONICAL);
    write("bad.ves", b"fn x( ");
    write("rec.ves", b"fn a() -> i64 {   1 }\nfn b( \n");
    write("big.ves", &vec![b' '; FMT_MAX_SOURCE_BYTES + 1]);
    write("edge.ves", &vec![b'\n'; FMT_MAX_SOURCE_BYTES]);
    write("latin.ves", b"fn main() -> i64 { 1 } // \xe9\n");
    write("..ves", MESSY);
    write(".ves", MESSY);
    write("a.ves.bak", MESSY);
    write("notes.txt", MESSY);
    write("sub/c.ves", MESSY);
    write("sub/b.ves", CANONICAL);
    write("sub/deep/d.ves", MESSY);
    write("sub/a/e.ves", MESSY);
    write("sub/x.txt", b"x\n");
    write(".hidden/h.ves", MESSY);
    write("target/t.ves", MESSY);
    write("bazel-out/z.ves", MESSY);
    write("targets/y.ves", MESSY);
    fs::create_dir_all(dir.join("empty")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
        std::os::unix::fs::symlink("a.ves", dir.join("link.ves")).unwrap();
        std::os::unix::fs::symlink("sub", dir.join("dirlink")).unwrap();
        std::os::unix::fs::symlink("missing", dir.join("dangling.ves")).unwrap();
        write("names/q\"\\\t\u{1}é.ves", MESSY);
        // A name that is not UTF-8 (APFS refuses it, so the test is Linux only).
        let name = dir
            .join("names")
            .join(std::ffi::OsStr::from_bytes(b"\xff.ves"));
        fs::write(name, MESSY).unwrap();
        write("ro.ves", MESSY);
        fs::set_permissions(dir.join("ro.ves"), fs::Permissions::from_mode(0o444)).unwrap();
    }
}

/// Every file under `dir` with its bytes; symbolic links as their targets.
#[cfg(target_os = "linux")]
fn fmt_snapshot(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(&current).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let rel = path.strip_prefix(dir).unwrap().display().to_string();
            if meta.file_type().is_symlink() {
                let target = fs::read_link(&path).unwrap();
                files.insert(rel, target.display().to_string().into_bytes());
            } else if meta.is_dir() {
                stack.push(path);
            } else {
                files.insert(rel, fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// `vesper fmt` over the fixture: every option, the single-file and workspace
/// reports, the walk's order and skips, and every refusal, by exit status,
/// stdout, stderr and the files it rewrote.
#[cfg(target_os = "linux")]
#[test]
fn fmt_answers_every_vector() {
    let scratch = Scratch::new("fmt");
    let mut failures = vec![];
    for case in FMT_CASES {
        let dir = scratch.0.join("run");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fmt_fixture(&dir);
        let before = fmt_snapshot(&dir);
        let output = vesper_in(&dir)
            .arg("fmt")
            .args(case.args)
            .env("RUST_BACKTRACE", "0")
            .output()
            .unwrap();
        let after = fmt_snapshot(&dir);
        let rewritten: Vec<&str> = after
            .iter()
            .filter(|(name, bytes)| before.get(*name) != Some(*bytes))
            .map(|(name, _)| name.as_str())
            .collect();
        let got = (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr(&output),
            rewritten,
        );
        let want = (
            Some(case.code),
            case.stdout.to_owned(),
            case.stderr.to_owned(),
            case.rewritten.to_vec(),
        );
        if got != want {
            failures.push(format!(
                "fmt {:?}:\n  want {want:?}\n  got  {got:?}",
                case.args
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[cfg(target_os = "linux")]
const FMT_CASES: &[FmtCase] = &[
    FmtCase {
        args: &[],
        code: 1,
        stdout: "fmt: formatted ./..ves\nfmt: formatted ./a.ves\nfmt: error ./bad.ves: cannot format source: Syntax { offset: 6 } at line 1, column 7\nfmt: formatted ./big.ves\nfmt: formatted ./edge.ves\nfmt: error ./latin.ves: fmt input must be UTF-8\nfmt: error ./rec.ves: cannot format source: Syntax { offset: 29 } at line 3, column 1\nfmt: formatted ./ro.ves\nfmt: formatted ./names/q\"\\\t\u{1}é.ves\nfmt: formatted ./names/�.ves\nfmt: formatted ./sub/c.ves\nfmt: formatted ./sub/a/e.ves\nfmt: formatted ./sub/deep/d.ves\nfmt: formatted ./targets/y.ves\nfmt: error (16 files, 11 formatted, 0 need formatting, 3 errors)\n",
        stderr: "vesper: 3 file(s) could not be formatted\n",
        rewritten: &[
            "..ves",
            "a.ves",
            "big.ves",
            "edge.ves",
            "names/q\"\\\t\u{1}é.ves",
            "names/�.ves",
            "ro.ves",
            "sub/a/e.ves",
            "sub/c.ves",
            "sub/deep/d.ves",
            "targets/y.ves",
        ],
    },
    FmtCase {
        args: &["--check"],
        code: 1,
        stdout: "fmt: needs_format ./..ves\nfmt: needs_format ./a.ves\nfmt: error ./bad.ves: cannot format source: Syntax { offset: 6 } at line 1, column 7\nfmt: needs_format ./big.ves\nfmt: needs_format ./edge.ves\nfmt: error ./latin.ves: fmt input must be UTF-8\nfmt: error ./rec.ves: cannot format source: Syntax { offset: 29 } at line 3, column 1\nfmt: needs_format ./ro.ves\nfmt: needs_format ./names/q\"\\\t\u{1}é.ves\nfmt: needs_format ./names/�.ves\nfmt: needs_format ./sub/c.ves\nfmt: needs_format ./sub/a/e.ves\nfmt: needs_format ./sub/deep/d.ves\nfmt: needs_format ./targets/y.ves\nfmt: error (16 files, 0 formatted, 11 need formatting, 3 errors)\n",
        stderr: "vesper: 3 file(s) could not be formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--json"],
        code: 1,
        stdout: "{\"check\":false,\"errors\":3,\"file_count\":16,\"files\":[{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./..ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./a.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":false,\"check\":false,\"input_bytes\":27,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./b.ves\",\"status\":\"unchanged\",\"width\":100},{\"error\":\"cannot format source: Syntax { offset: 6 } at line 1, column 7\",\"path\":\"./bad.ves\",\"status\":\"error\"},{\"changed\":true,\"check\":false,\"input_bytes\":262145,\"mode\":\"source\",\"output_bytes\":1,\"path\":\"./big.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":262144,\"mode\":\"source\",\"output_bytes\":1,\"path\":\"./edge.ves\",\"status\":\"formatted\",\"width\":100},{\"error\":\"fmt input must be UTF-8\",\"path\":\"./latin.ves\",\"status\":\"error\"},{\"error\":\"cannot format source: Syntax { offset: 29 } at line 3, column 1\",\"path\":\"./rec.ves\",\"status\":\"error\"},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./ro.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./names/q\\\"\\\\\\t\\u0001é.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./names/�.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":false,\"check\":false,\"input_bytes\":27,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./sub/b.ves\",\"status\":\"unchanged\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./sub/c.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./sub/a/e.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./sub/deep/d.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./targets/y.ves\",\"status\":\"formatted\",\"width\":100}],\"formatted\":11,\"mode\":\"source\",\"needs_format\":0,\"schema_version\":1,\"status\":\"error\",\"width\":100}\n",
        stderr: "vesper: 3 file(s) could not be formatted\n",
        rewritten: &[
            "..ves",
            "a.ves",
            "big.ves",
            "edge.ves",
            "names/q\"\\\t\u{1}é.ves",
            "names/�.ves",
            "ro.ves",
            "sub/a/e.ves",
            "sub/c.ves",
            "sub/deep/d.ves",
            "targets/y.ves",
        ],
    },
    FmtCase {
        args: &["--check", "--json"],
        code: 1,
        stdout: "{\"check\":true,\"errors\":3,\"file_count\":16,\"files\":[{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./..ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./a.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":false,\"check\":true,\"input_bytes\":27,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./b.ves\",\"status\":\"unchanged\",\"width\":100},{\"error\":\"cannot format source: Syntax { offset: 6 } at line 1, column 7\",\"path\":\"./bad.ves\",\"status\":\"error\"},{\"changed\":true,\"check\":true,\"input_bytes\":262145,\"mode\":\"source\",\"output_bytes\":1,\"path\":\"./big.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":262144,\"mode\":\"source\",\"output_bytes\":1,\"path\":\"./edge.ves\",\"status\":\"needs_format\",\"width\":100},{\"error\":\"fmt input must be UTF-8\",\"path\":\"./latin.ves\",\"status\":\"error\"},{\"error\":\"cannot format source: Syntax { offset: 29 } at line 3, column 1\",\"path\":\"./rec.ves\",\"status\":\"error\"},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./ro.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./names/q\\\"\\\\\\t\\u0001é.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./names/�.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":false,\"check\":true,\"input_bytes\":27,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./sub/b.ves\",\"status\":\"unchanged\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./sub/c.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./sub/a/e.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./sub/deep/d.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"./targets/y.ves\",\"status\":\"needs_format\",\"width\":100}],\"formatted\":0,\"mode\":\"source\",\"needs_format\":11,\"schema_version\":1,\"status\":\"error\",\"width\":100}\n",
        stderr: "vesper: 3 file(s) could not be formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--recovery"],
        code: 1,
        stdout: "fmt: formatted ./..ves\nfmt: formatted ./a.ves\nfmt: error ./latin.ves: fmt input must be UTF-8\nfmt: formatted ./rec.ves\nfmt: formatted ./ro.ves\nfmt: formatted ./names/q\"\\\t\u{1}é.ves\nfmt: formatted ./names/�.ves\nfmt: formatted ./sub/c.ves\nfmt: formatted ./sub/a/e.ves\nfmt: formatted ./sub/deep/d.ves\nfmt: formatted ./targets/y.ves\nfmt: error (16 files, 10 formatted, 0 need formatting, 1 errors)\n",
        stderr: "vesper: 1 file(s) could not be formatted\n",
        rewritten: &[
            "..ves",
            "a.ves",
            "names/q\"\\\t\u{1}é.ves",
            "names/�.ves",
            "rec.ves",
            "ro.ves",
            "sub/a/e.ves",
            "sub/c.ves",
            "sub/deep/d.ves",
            "targets/y.ves",
        ],
    },
    FmtCase {
        args: &["--recovery", "--check", "--json"],
        code: 1,
        stdout: "{\"check\":true,\"errors\":1,\"file_count\":16,\"files\":[{\"changed\":true,\"check\":true,\"edits\":1,\"input_bytes\":25,\"mode\":\"recovery\",\"output_bytes\":27,\"path\":\"./..ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"edits\":1,\"input_bytes\":25,\"mode\":\"recovery\",\"output_bytes\":27,\"path\":\"./a.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":false,\"check\":true,\"edits\":0,\"input_bytes\":27,\"mode\":\"recovery\",\"output_bytes\":27,\"path\":\"./b.ves\",\"status\":\"unchanged\",\"width\":100},{\"changed\":false,\"check\":true,\"edits\":0,\"input_bytes\":6,\"mode\":\"recovery\",\"output_bytes\":6,\"path\":\"./bad.ves\",\"status\":\"unchanged\",\"width\":100},{\"changed\":false,\"check\":true,\"edits\":0,\"input_bytes\":262145,\"mode\":\"recovery\",\"output_bytes\":262145,\"path\":\"./big.ves\",\"status\":\"unchanged\",\"width\":100},{\"changed\":false,\"check\":true,\"edits\":0,\"input_bytes\":262144,\"mode\":\"recovery\",\"output_bytes\":262144,\"path\":\"./edge.ves\",\"status\":\"unchanged\",\"width\":100},{\"error\":\"fmt input must be UTF-8\",\"path\":\"./latin.ves\",\"status\":\"error\"},{\"changed\":true,\"check\":true,\"edits\":1,\"input_bytes\":29,\"mode\":\"recovery\",\"output_bytes\":31,\"path\":\"./rec.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"edits\":1,\"input_bytes\":25,\"mode\":\"recovery\",\"output_bytes\":27,\"path\":\"./ro.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"edits\":1,\"input_bytes\":25,\"mode\":\"recovery\",\"output_bytes\":27,\"path\":\"./names/q\\\"\\\\\\t\\u0001é.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"edits\":1,\"input_bytes\":25,\"mode\":\"recovery\",\"output_bytes\":27,\"path\":\"./names/�.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":false,\"check\":true,\"edits\":0,\"input_bytes\":27,\"mode\":\"recovery\",\"output_bytes\":27,\"path\":\"./sub/b.ves\",\"status\":\"unchanged\",\"width\":100},{\"changed\":true,\"check\":true,\"edits\":1,\"input_bytes\":25,\"mode\":\"recovery\",\"output_bytes\":27,\"path\":\"./sub/c.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"edits\":1,\"input_bytes\":25,\"mode\":\"recovery\",\"output_bytes\":27,\"path\":\"./sub/a/e.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"edits\":1,\"input_bytes\":25,\"mode\":\"recovery\",\"output_bytes\":27,\"path\":\"./sub/deep/d.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"edits\":1,\"input_bytes\":25,\"mode\":\"recovery\",\"output_bytes\":27,\"path\":\"./targets/y.ves\",\"status\":\"needs_format\",\"width\":100}],\"formatted\":0,\"mode\":\"recovery\",\"needs_format\":10,\"schema_version\":1,\"status\":\"error\",\"width\":100}\n",
        stderr: "vesper: 1 file(s) could not be formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["."],
        code: 1,
        stdout: "fmt: formatted ./..ves\nfmt: formatted ./a.ves\nfmt: error ./bad.ves: cannot format source: Syntax { offset: 6 } at line 1, column 7\nfmt: formatted ./big.ves\nfmt: formatted ./edge.ves\nfmt: error ./latin.ves: fmt input must be UTF-8\nfmt: error ./rec.ves: cannot format source: Syntax { offset: 29 } at line 3, column 1\nfmt: formatted ./ro.ves\nfmt: formatted ./names/q\"\\\t\u{1}é.ves\nfmt: formatted ./names/�.ves\nfmt: formatted ./sub/c.ves\nfmt: formatted ./sub/a/e.ves\nfmt: formatted ./sub/deep/d.ves\nfmt: formatted ./targets/y.ves\nfmt: error (16 files, 11 formatted, 0 need formatting, 3 errors)\n",
        stderr: "vesper: 3 file(s) could not be formatted\n",
        rewritten: &[
            "..ves",
            "a.ves",
            "big.ves",
            "edge.ves",
            "names/q\"\\\t\u{1}é.ves",
            "names/�.ves",
            "ro.ves",
            "sub/a/e.ves",
            "sub/c.ves",
            "sub/deep/d.ves",
            "targets/y.ves",
        ],
    },
    FmtCase {
        args: &["./"],
        code: 1,
        stdout: "fmt: formatted ./..ves\nfmt: formatted ./a.ves\nfmt: error ./bad.ves: cannot format source: Syntax { offset: 6 } at line 1, column 7\nfmt: formatted ./big.ves\nfmt: formatted ./edge.ves\nfmt: error ./latin.ves: fmt input must be UTF-8\nfmt: error ./rec.ves: cannot format source: Syntax { offset: 29 } at line 3, column 1\nfmt: formatted ./ro.ves\nfmt: formatted ./names/q\"\\\t\u{1}é.ves\nfmt: formatted ./names/�.ves\nfmt: formatted ./sub/c.ves\nfmt: formatted ./sub/a/e.ves\nfmt: formatted ./sub/deep/d.ves\nfmt: formatted ./targets/y.ves\nfmt: error (16 files, 11 formatted, 0 need formatting, 3 errors)\n",
        stderr: "vesper: 3 file(s) could not be formatted\n",
        rewritten: &[
            "..ves",
            "a.ves",
            "big.ves",
            "edge.ves",
            "names/q\"\\\t\u{1}é.ves",
            "names/�.ves",
            "ro.ves",
            "sub/a/e.ves",
            "sub/c.ves",
            "sub/deep/d.ves",
            "targets/y.ves",
        ],
    },
    FmtCase {
        args: &[".", "sub"],
        code: 1,
        stdout: "fmt: formatted ./..ves\nfmt: formatted ./a.ves\nfmt: error ./bad.ves: cannot format source: Syntax { offset: 6 } at line 1, column 7\nfmt: formatted ./big.ves\nfmt: formatted ./edge.ves\nfmt: error ./latin.ves: fmt input must be UTF-8\nfmt: error ./rec.ves: cannot format source: Syntax { offset: 29 } at line 3, column 1\nfmt: formatted ./ro.ves\nfmt: formatted ./names/q\"\\\t\u{1}é.ves\nfmt: formatted ./names/�.ves\nfmt: formatted ./sub/c.ves\nfmt: formatted ./sub/a/e.ves\nfmt: formatted ./sub/deep/d.ves\nfmt: formatted ./targets/y.ves\nfmt: error (20 files, 11 formatted, 0 need formatting, 3 errors)\n",
        stderr: "vesper: 3 file(s) could not be formatted\n",
        rewritten: &[
            "..ves",
            "a.ves",
            "big.ves",
            "edge.ves",
            "names/q\"\\\t\u{1}é.ves",
            "names/�.ves",
            "ro.ves",
            "sub/a/e.ves",
            "sub/c.ves",
            "sub/deep/d.ves",
            "targets/y.ves",
        ],
    },
    FmtCase {
        args: &["sub"],
        code: 0,
        stdout: "fmt: formatted sub/c.ves\nfmt: formatted sub/a/e.ves\nfmt: formatted sub/deep/d.ves\nfmt: formatted (4 files, 3 formatted, 0 need formatting, 0 errors)\n",
        stderr: "",
        rewritten: &["sub/a/e.ves", "sub/c.ves", "sub/deep/d.ves"],
    },
    FmtCase {
        args: &["sub/"],
        code: 0,
        stdout: "fmt: formatted sub/c.ves\nfmt: formatted sub/a/e.ves\nfmt: formatted sub/deep/d.ves\nfmt: formatted (4 files, 3 formatted, 0 need formatting, 0 errors)\n",
        stderr: "",
        rewritten: &["sub/a/e.ves", "sub/c.ves", "sub/deep/d.ves"],
    },
    FmtCase {
        args: &["sub//", "--json"],
        code: 0,
        stdout: "{\"check\":false,\"errors\":0,\"file_count\":4,\"files\":[{\"changed\":false,\"check\":false,\"input_bytes\":27,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"sub//b.ves\",\"status\":\"unchanged\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"sub//c.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"sub//a/e.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"sub//deep/d.ves\",\"status\":\"formatted\",\"width\":100}],\"formatted\":3,\"mode\":\"source\",\"needs_format\":0,\"schema_version\":1,\"status\":\"formatted\",\"width\":100}\n",
        stderr: "",
        rewritten: &["sub/a/e.ves", "sub/c.ves", "sub/deep/d.ves"],
    },
    FmtCase {
        args: &["sub", "a.ves", "--check"],
        code: 1,
        stdout: "fmt: needs_format sub/c.ves\nfmt: needs_format sub/a/e.ves\nfmt: needs_format sub/deep/d.ves\nfmt: needs_format a.ves\nfmt: needs_format (5 files, 0 formatted, 4 need formatting, 0 errors)\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["sub", "--check", "--json"],
        code: 1,
        stdout: "{\"check\":true,\"errors\":0,\"file_count\":4,\"files\":[{\"changed\":false,\"check\":true,\"input_bytes\":27,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"sub/b.ves\",\"status\":\"unchanged\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"sub/c.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"sub/a/e.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"sub/deep/d.ves\",\"status\":\"needs_format\",\"width\":100}],\"formatted\":0,\"mode\":\"source\",\"needs_format\":3,\"schema_version\":1,\"status\":\"needs_format\",\"width\":100}\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["a.ves"],
        code: 0,
        stdout: "fmt: formatted\n",
        stderr: "",
        rewritten: &["a.ves"],
    },
    FmtCase {
        args: &["a.ves", "--check"],
        code: 1,
        stdout: "fmt: needs_format\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--json", "a.ves"],
        code: 0,
        stdout: "{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"schema_version\":1,\"status\":\"formatted\",\"width\":100}\n",
        stderr: "",
        rewritten: &["a.ves"],
    },
    FmtCase {
        args: &["--json", "--check", "a.ves"],
        code: 1,
        stdout: "{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"schema_version\":1,\"status\":\"needs_format\",\"width\":100}\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--recovery", "--json", "a.ves"],
        code: 0,
        stdout: "{\"changed\":true,\"check\":false,\"edits\":1,\"input_bytes\":25,\"mode\":\"recovery\",\"output_bytes\":27,\"schema_version\":1,\"status\":\"formatted\",\"width\":100}\n",
        stderr: "",
        rewritten: &["a.ves"],
    },
    FmtCase {
        args: &["a.ves", "a.ves"],
        code: 0,
        stdout: "fmt: formatted a.ves\nfmt: formatted (2 files, 1 formatted, 0 need formatting, 0 errors)\n",
        stderr: "",
        rewritten: &["a.ves"],
    },
    FmtCase {
        args: &["a.ves", "b.ves", "--json"],
        code: 0,
        stdout: "{\"check\":false,\"errors\":0,\"file_count\":2,\"files\":[{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"a.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":false,\"check\":false,\"input_bytes\":27,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"b.ves\",\"status\":\"unchanged\",\"width\":100}],\"formatted\":1,\"mode\":\"source\",\"needs_format\":0,\"schema_version\":1,\"status\":\"formatted\",\"width\":100}\n",
        stderr: "",
        rewritten: &["a.ves"],
    },
    FmtCase {
        args: &["b.ves"],
        code: 0,
        stdout: "fmt: unchanged\n",
        stderr: "",
        rewritten: &[],
    },
    FmtCase {
        args: &["b.ves", "--json"],
        code: 0,
        stdout: "{\"changed\":false,\"check\":false,\"input_bytes\":27,\"mode\":\"source\",\"output_bytes\":27,\"schema_version\":1,\"status\":\"unchanged\",\"width\":100}\n",
        stderr: "",
        rewritten: &[],
    },
    FmtCase {
        args: &["bad.ves"],
        code: 1,
        stdout: "",
        stderr: "vesper: cannot format source: Syntax { offset: 6 } at line 1, column 7\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["bad.ves", "--json"],
        code: 1,
        stdout: "{\"error\":\"cannot format source: Syntax { offset: 6 } at line 1, column 7\",\"schema_version\":1,\"status\":\"error\"}\n",
        stderr: "vesper: cannot format source: Syntax { offset: 6 } at line 1, column 7\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["bad.ves", "a.ves"],
        code: 1,
        stdout: "fmt: error bad.ves: cannot format source: Syntax { offset: 6 } at line 1, column 7\nfmt: formatted a.ves\nfmt: error (2 files, 1 formatted, 0 need formatting, 1 errors)\n",
        stderr: "vesper: 1 file(s) could not be formatted\n",
        rewritten: &["a.ves"],
    },
    FmtCase {
        args: &["rec.ves"],
        code: 1,
        stdout: "",
        stderr: "vesper: cannot format source: Syntax { offset: 29 } at line 3, column 1\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["rec.ves", "--recovery"],
        code: 0,
        stdout: "fmt: formatted\n",
        stderr: "",
        rewritten: &["rec.ves"],
    },
    FmtCase {
        args: &["rec.ves", "--recovery", "--json"],
        code: 0,
        stdout: "{\"changed\":true,\"check\":false,\"edits\":1,\"input_bytes\":29,\"mode\":\"recovery\",\"output_bytes\":31,\"schema_version\":1,\"status\":\"formatted\",\"width\":100}\n",
        stderr: "",
        rewritten: &["rec.ves"],
    },
    FmtCase {
        args: &["rec.ves", "--recovery", "--check"],
        code: 1,
        stdout: "fmt: needs_format\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["big.ves"],
        code: 0,
        stdout: "fmt: formatted\n",
        stderr: "",
        rewritten: &["big.ves"],
    },
    FmtCase {
        args: &["big.ves", "--json"],
        code: 0,
        stdout: "{\"changed\":true,\"check\":false,\"input_bytes\":262145,\"mode\":\"source\",\"output_bytes\":1,\"schema_version\":1,\"status\":\"formatted\",\"width\":100}\n",
        stderr: "",
        rewritten: &["big.ves"],
    },
    FmtCase {
        args: &["edge.ves", "--json"],
        code: 0,
        stdout: "{\"changed\":true,\"check\":false,\"input_bytes\":262144,\"mode\":\"source\",\"output_bytes\":1,\"schema_version\":1,\"status\":\"formatted\",\"width\":100}\n",
        stderr: "",
        rewritten: &["edge.ves"],
    },
    FmtCase {
        args: &["latin.ves", "--json"],
        code: 1,
        stdout: "{\"error\":\"fmt input must be UTF-8\",\"schema_version\":1,\"status\":\"error\"}\n",
        stderr: "vesper: fmt input must be UTF-8\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["notes.txt"],
        code: 0,
        stdout: "fmt: formatted\n",
        stderr: "",
        rewritten: &["notes.txt"],
    },
    FmtCase {
        args: &["..ves", "--json"],
        code: 0,
        stdout: "{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"schema_version\":1,\"status\":\"formatted\",\"width\":100}\n",
        stderr: "",
        rewritten: &["..ves"],
    },
    FmtCase {
        args: &["missing.ves"],
        code: 1,
        stdout: "",
        stderr: "vesper: No such file or directory (os error 2)\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["missing.ves", "--json"],
        code: 1,
        stdout: "{\"error\":\"No such file or directory (os error 2)\",\"schema_version\":1,\"status\":\"error\"}\n",
        stderr: "vesper: No such file or directory (os error 2)\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["missing.ves", "b.ves", "--json"],
        code: 1,
        stdout: "{\"check\":false,\"errors\":1,\"file_count\":2,\"files\":[{\"error\":\"No such file or directory (os error 2)\",\"path\":\"missing.ves\",\"status\":\"error\"},{\"changed\":false,\"check\":false,\"input_bytes\":27,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"b.ves\",\"status\":\"unchanged\",\"width\":100}],\"formatted\":0,\"mode\":\"source\",\"needs_format\":0,\"schema_version\":1,\"status\":\"error\",\"width\":100}\n",
        stderr: "vesper: 1 file(s) could not be formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["nodir/x.ves"],
        code: 1,
        stdout: "",
        stderr: "vesper: No such file or directory (os error 2)\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["empty"],
        code: 0,
        stdout: "fmt: unchanged (0 files, 0 formatted, 0 need formatting, 0 errors)\n",
        stderr: "",
        rewritten: &[],
    },
    FmtCase {
        args: &["empty", "--json"],
        code: 0,
        stdout: "{\"check\":false,\"errors\":0,\"file_count\":0,\"files\":[],\"formatted\":0,\"mode\":\"source\",\"needs_format\":0,\"schema_version\":1,\"status\":\"unchanged\",\"width\":100}\n",
        stderr: "",
        rewritten: &[],
    },
    FmtCase {
        args: &["target"],
        code: 0,
        stdout: "fmt: formatted target/t.ves\nfmt: formatted (1 files, 1 formatted, 0 need formatting, 0 errors)\n",
        stderr: "",
        rewritten: &["target/t.ves"],
    },
    FmtCase {
        args: &[".hidden", "--check"],
        code: 1,
        stdout: "fmt: needs_format .hidden/h.ves\nfmt: needs_format (1 files, 0 formatted, 1 need formatting, 0 errors)\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--bogus"],
        code: 1,
        stdout: "",
        stderr: "vesper: unknown fmt option '--bogus'\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--bogus", "--json"],
        code: 1,
        stdout: "{\"error\":\"unknown fmt option '--bogus'\",\"schema_version\":1,\"status\":\"error\"}\n",
        stderr: "vesper: unknown fmt option '--bogus'\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["-x"],
        code: 1,
        stdout: "",
        stderr: "vesper: unknown fmt option '-x'\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["-x", "--json"],
        code: 1,
        stdout: "{\"error\":\"unknown fmt option '-x'\",\"schema_version\":1,\"status\":\"error\"}\n",
        stderr: "vesper: unknown fmt option '-x'\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--", "--check"],
        code: 1,
        stdout: "",
        stderr: "vesper: No such file or directory (os error 2)\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--", "-h"],
        code: 1,
        stdout: "",
        stderr: "vesper: No such file or directory (os error 2)\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--check", "--", "a.ves"],
        code: 1,
        stdout: "fmt: needs_format\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--json", "--", "--help"],
        code: 1,
        stdout: "{\"error\":\"No such file or directory (os error 2)\",\"schema_version\":1,\"status\":\"error\"}\n",
        stderr: "vesper: No such file or directory (os error 2)\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--", "--json", "a.ves"],
        code: 1,
        stdout: "fmt: error --json: No such file or directory (os error 2)\nfmt: formatted a.ves\nfmt: error (2 files, 1 formatted, 0 need formatting, 1 errors)\n",
        stderr: "vesper: 1 file(s) could not be formatted\n",
        rewritten: &["a.ves"],
    },
    FmtCase {
        args: &[""],
        code: 1,
        stdout: "",
        stderr: "vesper: No such file or directory (os error 2)\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["link.ves"],
        code: 1,
        stdout: "",
        stderr: "vesper: fmt requires a regular file without final symlinks\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["link.ves", "--json"],
        code: 1,
        stdout: "{\"error\":\"fmt requires a regular file without final symlinks\",\"schema_version\":1,\"status\":\"error\"}\n",
        stderr: "vesper: fmt requires a regular file without final symlinks\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["dirlink"],
        code: 1,
        stdout: "",
        stderr: "vesper: fmt requires a regular file without final symlinks\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["dirlink", "--json"],
        code: 1,
        stdout: "{\"error\":\"fmt requires a regular file without final symlinks\",\"schema_version\":1,\"status\":\"error\"}\n",
        stderr: "vesper: fmt requires a regular file without final symlinks\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["dangling.ves"],
        code: 1,
        stdout: "",
        stderr: "vesper: fmt requires a regular file without final symlinks\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["names"],
        code: 0,
        stdout: "fmt: formatted names/q\"\\\t\u{1}é.ves\nfmt: formatted names/�.ves\nfmt: formatted (2 files, 2 formatted, 0 need formatting, 0 errors)\n",
        stderr: "",
        rewritten: &["names/q\"\\\t\u{1}é.ves", "names/�.ves"],
    },
    FmtCase {
        args: &["names", "--json"],
        code: 0,
        stdout: "{\"check\":false,\"errors\":0,\"file_count\":2,\"files\":[{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"names/q\\\"\\\\\\t\\u0001é.ves\",\"status\":\"formatted\",\"width\":100},{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"names/�.ves\",\"status\":\"formatted\",\"width\":100}],\"formatted\":2,\"mode\":\"source\",\"needs_format\":0,\"schema_version\":1,\"status\":\"formatted\",\"width\":100}\n",
        stderr: "",
        rewritten: &["names/q\"\\\t\u{1}é.ves", "names/�.ves"],
    },
    FmtCase {
        args: &["names", "--check", "--json"],
        code: 1,
        stdout: "{\"check\":true,\"errors\":0,\"file_count\":2,\"files\":[{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"names/q\\\"\\\\\\t\\u0001é.ves\",\"status\":\"needs_format\",\"width\":100},{\"changed\":true,\"check\":true,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"path\":\"names/�.ves\",\"status\":\"needs_format\",\"width\":100}],\"formatted\":0,\"mode\":\"source\",\"needs_format\":2,\"schema_version\":1,\"status\":\"needs_format\",\"width\":100}\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["ro.ves"],
        code: 0,
        stdout: "fmt: formatted\n",
        stderr: "",
        rewritten: &["ro.ves"],
    },
    FmtCase {
        args: &["ro.ves", "--json"],
        code: 0,
        stdout: "{\"changed\":true,\"check\":false,\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"schema_version\":1,\"status\":\"formatted\",\"width\":100}\n",
        stderr: "",
        rewritten: &["ro.ves"],
    },
    FmtCase {
        args: &["--check", "--diff", "a.ves"],
        code: 1,
        stdout: "--- a/a.ves\n+++ b/a.ves\n@@ -1 +1,3 @@\n-fn main() -> i64 {   1 }\n+fn main() -> i64 {\n+    1\n+}\nfmt: needs_format\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--diff", "a.ves"],
        code: 1,
        stdout: "--- a/a.ves\n+++ b/a.ves\n@@ -1 +1,3 @@\n-fn main() -> i64 {   1 }\n+fn main() -> i64 {\n+    1\n+}\nfmt: needs_format\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--diff", "b.ves"],
        code: 0,
        stdout: "fmt: unchanged\n",
        stderr: "",
        rewritten: &[],
    },
    FmtCase {
        args: &["--diff", "--json", "a.ves"],
        code: 1,
        stdout: "{\"changed\":true,\"check\":true,\"diff\":\"--- a/a.ves\\n+++ b/a.ves\\n@@ -1 +1,3 @@\\n-fn main() -> i64 {   1 }\\n+fn main() -> i64 {\\n+    1\\n+}\\n\",\"input_bytes\":25,\"mode\":\"source\",\"output_bytes\":27,\"schema_version\":1,\"status\":\"needs_format\",\"width\":100}\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--check", "--diff", "a.ves", "b.ves"],
        code: 1,
        stdout: "--- a/a.ves\n+++ b/a.ves\n@@ -1 +1,3 @@\n-fn main() -> i64 {   1 }\n+fn main() -> i64 {\n+    1\n+}\nfmt: needs_format a.ves\nfmt: needs_format (2 files, 0 formatted, 1 need formatting, 0 errors)\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--exclude", "sub", "--check", "sub"],
        code: 0,
        stdout: "fmt: unchanged (0 files, 0 formatted, 0 need formatting, 0 errors)\n",
        stderr: "",
        rewritten: &[],
    },
    FmtCase {
        args: &[
            "--check",
            "--exclude",
            "sub/deep",
            "--exclude",
            "./sub/a/",
            "sub",
        ],
        code: 1,
        stdout: "fmt: needs_format sub/c.ves\nfmt: needs_format (2 files, 0 formatted, 1 need formatting, 0 errors)\n",
        stderr: "vesper: source is not canonically formatted\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--exclude"],
        code: 1,
        stdout: "",
        stderr: "vesper: fmt option '--exclude' needs a value\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--exclude-from", "missing.txt"],
        code: 1,
        stdout: "",
        stderr: "vesper: cannot read exclusion file missing.txt\n",
        rewritten: &[],
    },
    FmtCase {
        args: &["--diff", "bad.ves"],
        code: 1,
        stdout: "",
        stderr: "vesper: cannot format source: Syntax { offset: 6 } at line 1, column 7\n",
        rewritten: &[],
    },
];

/// What `vesper fmt` does with standard input (`-`, `--stdin`): the formatted
/// text on standard output, a diff for `--check --diff`, a syntax error's
/// place, and the refusal of paths beside it.
#[cfg(target_os = "linux")]
#[test]
fn fmt_reads_standard_input() {
    use std::{io::Write as _, process::Stdio};
    let scratch = Scratch::new("fmt-stdin");
    let run = |args: &[&str], input: &[u8]| {
        let mut child = vesper_in(&scratch.0)
            .arg("fmt")
            .args(args)
            .env("RUST_BACKTRACE", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A refusal can exit before it reads, closing the pipe.
        let _ = child.stdin.take().unwrap().write_all(input);
        let output = child.wait_with_output().unwrap();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr(&output),
        )
    };
    let answers = [
        (
            run(&["-"], MESSY),
            (Some(0), "fn main() -> i64 {\n    1\n}\n", ""),
        ),
        (
            run(&["--stdin"], CANONICAL),
            (Some(0), "fn main() -> i64 {\n    1\n}\n", ""),
        ),
        (run(&["--stdin", "--check"], CANONICAL), (Some(0), "", "")),
        (
            run(&["--stdin", "--check"], MESSY),
            (Some(1), "", "vesper: source is not canonically formatted\n"),
        ),
        (
            run(&["-", "--diff"], MESSY),
            (
                Some(1),
                "--- a/stdin\n+++ b/stdin\n@@ -1 +1,3 @@\n-fn main() -> i64 {   1 }\n+fn main() -> i64 {\n+    1\n+}\n",
                "vesper: source is not canonically formatted\n",
            ),
        ),
        (
            run(&["-"], b"fn x(\n  "),
            (
                Some(1),
                "",
                "vesper: cannot format source: Syntax { offset: 8 } at line 2, column 3\n",
            ),
        ),
        (
            run(&["-", "a.ves"], MESSY),
            (
                Some(1),
                "",
                "vesper: fmt --stdin cannot be combined with paths\n",
            ),
        ),
        (
            run(&["-", "--json"], MESSY),
            (
                Some(1),
                "{\"error\":\"fmt --stdin cannot write a --json report\",\"schema_version\":1,\"status\":\"error\"}\n",
                "vesper: fmt --stdin cannot write a --json report\n",
            ),
        ),
    ];
    for (got, (code, stdout, stderr)) in answers {
        assert_eq!(got, (code, stdout.to_owned(), stderr.to_owned()));
    }
}

/// What a read-only command prints for one argument vector.
struct Answer {
    args: &'static [&'static str],
    code: i32,
    stdout: &'static str,
    stderr: &'static str,
}

fn seed_graph_tree(dir: &Path) {
    let lock = serde_json::json!({
        "schema_version": 1,
        "roots": ["@acme/app"],
        "packages": [
            {
                "name": "@acme/app",
                "version": "1.0.0",
                "source": { "kind": "path", "path": "." },
                "digest": "0".repeat(64),
                "features": [],
                "capability_ceiling": ["Fail"],
                "required_capabilities": ["Fail"],
                "forbid_unsafe_ffi": true,
                "dependencies": [
                    {
                        "package": "@acme/lib",
                        "requirement": "^1.0",
                        "allowed_capabilities": ["Fail"],
                        "requested_features": ["std"]
                    }
                ],
                "system_dependencies": []
            },
            {
                "name": "@acme/lib",
                "version": "1.2.0",
                "source": { "kind": "path", "path": "lib" },
                "digest": "1".repeat(64),
                "features": ["std"],
                "capability_ceiling": ["Fail"],
                "required_capabilities": [],
                "forbid_unsafe_ffi": true,
                "dependencies": [],
                "system_dependencies": []
            }
        ],
        "system_packages": []
    });
    fs::write(
        dir.join("Loom.lock"),
        serde_json::to_vec_pretty(&lock).unwrap(),
    )
    .unwrap();
    fs::write(dir.join("bad.lock"), "{not-json").unwrap();
    // A snapshot in the `Solution` schema that validates, with a native
    // dependency, an unused native selection and an unreachable package,
    // and one that does not (a root the selections do not meet).
    let valid = serde_json::json!({
        "schema_version": 1,
        "roots": [{ "name": "@acme/app", "version": "^1" }],
        "packages": [
            {
                "manifest": {
                    "package": {
                        "name": "@acme/app",
                        "version": "1.0.0",
                        "edition": "2026",
                        "capability_ceiling": ["Fail", "Net"]
                    },
                    "dependencies": {
                        "@acme/lib": { "version": "^1.2", "effects": ["Fail", "Net"], "features": ["std"] }
                    },
                    "features": {
                        "default": { "enables_effects": ["Fail"], "sys_deps": ["zlib ^1.2"] }
                    }
                },
                "features": ["default"]
            },
            {
                "manifest": {
                    "package": {
                        "name": "@acme/lib",
                        "version": "1.2.0",
                        "edition": "2026",
                        "capability_ceiling": ["Fail", "Net"]
                    },
                    "features": { "std": { "enables_effects": ["Net"] } }
                }
            },
            {
                "manifest": {
                    "package": { "name": "@acme/unused", "version": "0.1.0", "edition": "2026" }
                }
            }
        ],
        "system_packages": [
            { "name": "zlib", "version": "1.2.13" },
            { "name": "libc", "version": "0.2.0" }
        ]
    });
    fs::write(
        dir.join("valid.lock"),
        serde_json::to_vec_pretty(&valid).unwrap(),
    )
    .unwrap();
    let mut invalid = valid;
    invalid["roots"][0]["version"] = serde_json::json!("^9");
    fs::write(
        dir.join("invalid.lock"),
        serde_json::to_vec(&invalid).unwrap(),
    )
    .unwrap();
    fs::write(
        dir.join("empty.lock"),
        r#"{"schema_version":1,"roots":[],"packages":[],"system_packages":[]}"#,
    )
    .unwrap();
}

/// `vesper graph` over a lock snapshot fixture: help, argument errors, the
/// text, JSON and DOT reports, package filters, inverted edges and the
/// refusals of a damaged, empty or invalid snapshot.
#[test]
fn graph_answers_every_vector() {
    let scratch = Scratch::new("graph");
    seed_graph_tree(&scratch.0);
    let mut failures = vec![];
    for case in GRAPH_CASES {
        let output = vesper_in(&scratch.0).args(case.args).output().unwrap();
        let got = (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr(&output),
        );
        let want = (
            Some(case.code),
            case.stdout.to_owned(),
            case.stderr.to_owned(),
        );
        if got != want {
            failures.push(format!("{:?}:\n  want {want:?}\n  got  {got:?}", case.args));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const GRAPH_CASES: &[Answer] = &[
    Answer {
        args: &["graph", "--help"],
        code: 0,
        stdout: "Usage: vesper graph [Loom.lock] [--package @org/name] [--invert] [--json|--dot]\n\nInspect declared snapshot metadata without resolving, executing or modifying files.\n--package selects a reachable package and its dependency closure.\n--invert follows dependents instead, and reverses drawn arrows.\n--json emits the versioned inspection report; --dot emits Graphviz DOT.\n",
        stderr: "",
    },
    Answer {
        args: &["graph", "-h"],
        code: 0,
        stdout: "Usage: vesper graph [Loom.lock] [--package @org/name] [--invert] [--json|--dot]\n\nInspect declared snapshot metadata without resolving, executing or modifying files.\n--package selects a reachable package and its dependency closure.\n--invert follows dependents instead, and reverses drawn arrows.\n--json emits the versioned inspection report; --dot emits Graphviz DOT.\n",
        stderr: "",
    },
    Answer {
        args: &["graph", "--unknown"],
        code: 1,
        stdout: "",
        stderr: "vesper: unknown graph option '--unknown'\n",
    },
    Answer {
        args: &["graph", "--package"],
        code: 1,
        stdout: "",
        stderr: "vesper: --package requires a package name\n",
    },
    Answer {
        args: &["graph", "--package", "@acme/app", "--package", "@acme/lib"],
        code: 1,
        stdout: "",
        stderr: "vesper: --package may only be specified once\n",
    },
    Answer {
        args: &["graph", "--package", "bad", "--json", "--dot"],
        code: 1,
        stdout: "",
        stderr: "vesper: invalid package name 'bad'; use @org/name or reserved std/name\n",
    },
    Answer {
        args: &["graph", "--json", "--dot"],
        code: 1,
        stdout: "",
        stderr: "vesper: --json and --dot cannot be combined\n",
    },
    Answer {
        args: &["graph", "Loom.lock", "bad.lock"],
        code: 1,
        stdout: "",
        stderr: "vesper: graph accepts one solution snapshot\n",
    },
    Answer {
        args: &["graph", "missing.lock"],
        code: 1,
        stdout: "",
        stderr: "vesper: missing.lock: No such file or directory (os error 2)\n",
    },
    Answer {
        args: &["graph", "bad.lock"],
        code: 1,
        stdout: "",
        stderr: "vesper: bad.lock: invalid lockfile: key must be a string at line 1 column 2\n",
    },
    Answer {
        args: &["graph", "empty.lock"],
        code: 1,
        stdout: "",
        stderr: "vesper: snapshot must declare at least one root\n",
    },
    Answer {
        args: &["graph", "empty.lock", "--json"],
        code: 1,
        stdout: "{\n  \"error\": {\n    \"diagnostics\": [],\n    \"kind\": \"invalid_snapshot\",\n    \"message\": \"snapshot must declare at least one root\"\n  },\n  \"schema_version\": 1,\n  \"status\": \"error\"\n}\n",
        stderr: "vesper: snapshot must declare at least one root\n",
    },
    Answer {
        args: &["graph"],
        code: 1,
        stdout: "",
        stderr: "vesper: Loom.lock: invalid lockfile: unknown field `capability_ceiling`, expected `manifest` or `features` at line 4 column 26\n",
    },
    Answer {
        args: &["graph", "Loom.lock", "--json"],
        code: 1,
        stdout: "",
        stderr: "vesper: Loom.lock: invalid lockfile: unknown field `capability_ceiling`, expected `manifest` or `features` at line 4 column 26\n",
    },
    Answer {
        args: &["graph", "Loom.lock", "--dot"],
        code: 1,
        stdout: "",
        stderr: "vesper: Loom.lock: invalid lockfile: unknown field `capability_ceiling`, expected `manifest` or `features` at line 4 column 26\n",
    },
    Answer {
        args: &["graph", "--package", "@acme/lib", "--invert"],
        code: 1,
        stdout: "",
        stderr: "vesper: Loom.lock: invalid lockfile: unknown field `capability_ceiling`, expected `manifest` or `features` at line 4 column 26\n",
    },
    Answer {
        args: &["graph", "--package", "@acme/missing", "--json"],
        code: 1,
        stdout: "",
        stderr: "vesper: Loom.lock: invalid lockfile: unknown field `capability_ceiling`, expected `manifest` or `features` at line 4 column 26\n",
    },
    Answer {
        args: &["graph", "valid.lock"],
        code: 0,
        stdout: "Package graph (declared metadata; dependencies)\nCapability requirements describe the full validated snapshot, including when filtered.\n@acme/app 1.0.0 [root]\n  features: [default]\n  declared ceiling: [Fail, Net]\n  required capabilities: [Fail, Net]\n  forbid unsafe FFI: true\n@acme/lib 1.2.0\n  features: [std]\n  declared ceiling: [Fail, Net]\n  required capabilities: [Fail, Net]\n  forbid unsafe FFI: true\nDependency constraints (dependent -> dependency):\n  @acme/app -> @acme/lib: ^1.2; ceiling [Fail, Net]; requested features [std]\n  @acme/app -> native zlib 1.2.13: ^1.2\nUnreachable packages excluded: @acme/unused\nUnused native selections excluded: [libc]\n",
        stderr: "",
    },
    Answer {
        args: &["graph", "valid.lock", "--json"],
        code: 0,
        stdout: "{\n  \"schema_version\": 1,\n  \"status\": \"graph\",\n  \"basis\": \"declared_metadata\",\n  \"direction\": \"dependencies\",\n  \"focus\": null,\n  \"snapshot_roots\": [\n    \"@acme/app\"\n  ],\n  \"packages\": {\n    \"@acme/app\": {\n      \"version\": \"1.0.0\",\n      \"features\": [\n        \"default\"\n      ],\n      \"capability_ceiling\": [\n        \"Fail\",\n        \"Net\"\n      ],\n      \"required_capabilities\": [\n        \"Fail\",\n        \"Net\"\n      ],\n      \"forbid_unsafe_ffi\": true,\n      \"is_root\": true\n    },\n    \"@acme/lib\": {\n      \"version\": \"1.2.0\",\n      \"features\": [\n        \"std\"\n      ],\n      \"capability_ceiling\": [\n        \"Fail\",\n        \"Net\"\n      ],\n      \"required_capabilities\": [\n        \"Fail\",\n        \"Net\"\n      ],\n      \"forbid_unsafe_ffi\": true,\n      \"is_root\": false\n    }\n  },\n  \"system_packages\": {\n    \"zlib\": \"1.2.13\"\n  },\n  \"dependencies\": [\n    {\n      \"dependent\": \"@acme/app\",\n      \"dependency\": \"@acme/lib\",\n      \"requirement\": \"^1.2\",\n      \"allowed_capabilities\": [\n        \"Fail\",\n        \"Net\"\n      ],\n      \"requested_features\": [\n        \"std\"\n      ]\n    }\n  ],\n  \"system_dependencies\": [\n    {\n      \"package\": \"@acme/app\",\n      \"system\": \"zlib\",\n      \"requirement\": \"^1.2\"\n    }\n  ],\n  \"unused_packages\": [\n    \"@acme/unused\"\n  ],\n  \"unused_system_packages\": [\n    \"libc\"\n  ]\n}\n",
        stderr: "",
    },
    Answer {
        args: &["graph", "valid.lock", "--dot"],
        code: 0,
        stdout: "digraph vesper {\n  graph [label=\"Declared metadata: dependencies\"];\n  \"pkg:@acme/app\" [shape=box, label=\"@acme/app 1.0.0 [root]\\nfeatures: [default]\\ndeclared: [Fail, Net]\\nrequired: [Fail, Net]\", peripheries=2];\n  \"pkg:@acme/lib\" [shape=box, label=\"@acme/lib 1.2.0\\nfeatures: [std]\\ndeclared: [Fail, Net]\\nrequired: [Fail, Net]\", peripheries=1];\n  \"sys:zlib\" [shape=ellipse, label=\"native zlib 1.2.13\"];\n  \"pkg:@acme/app\" -> \"pkg:@acme/lib\" [label=\"@acme/app requires @acme/lib\\nrequirement: ^1.2\\nceiling: [Fail, Net]\\nrequested features: [std]\"];\n  \"pkg:@acme/app\" -> \"sys:zlib\" [label=\"@acme/app requires native zlib\\nrequirement: ^1.2\"];\n}\n",
        stderr: "",
    },
    Answer {
        args: &[
            "graph",
            "valid.lock",
            "--package",
            "@acme/lib",
            "--invert",
            "--dot",
        ],
        code: 0,
        stdout: "digraph vesper {\n  graph [label=\"Declared metadata: dependents\"];\n  \"pkg:@acme/app\" [shape=box, label=\"@acme/app 1.0.0 [root]\\nfeatures: [default]\\ndeclared: [Fail, Net]\\nrequired: [Fail, Net]\", peripheries=2];\n  \"pkg:@acme/lib\" [shape=box, label=\"@acme/lib 1.2.0\\nfeatures: [std]\\ndeclared: [Fail, Net]\\nrequired: [Fail, Net]\", peripheries=1];\n  \"sys:zlib\" [shape=ellipse, label=\"native zlib 1.2.13\"];\n  \"pkg:@acme/lib\" -> \"pkg:@acme/app\" [label=\"@acme/app requires @acme/lib\\nrequirement: ^1.2\\nceiling: [Fail, Net]\\nrequested features: [std]\"];\n  \"sys:zlib\" -> \"pkg:@acme/app\" [label=\"@acme/app requires native zlib\\nrequirement: ^1.2\"];\n}\n",
        stderr: "",
    },
    Answer {
        args: &["graph", "valid.lock", "--package", "@acme/app", "--json"],
        code: 0,
        stdout: "{\n  \"schema_version\": 1,\n  \"status\": \"graph\",\n  \"basis\": \"declared_metadata\",\n  \"direction\": \"dependencies\",\n  \"focus\": \"@acme/app\",\n  \"snapshot_roots\": [\n    \"@acme/app\"\n  ],\n  \"packages\": {\n    \"@acme/app\": {\n      \"version\": \"1.0.0\",\n      \"features\": [\n        \"default\"\n      ],\n      \"capability_ceiling\": [\n        \"Fail\",\n        \"Net\"\n      ],\n      \"required_capabilities\": [\n        \"Fail\",\n        \"Net\"\n      ],\n      \"forbid_unsafe_ffi\": true,\n      \"is_root\": true\n    },\n    \"@acme/lib\": {\n      \"version\": \"1.2.0\",\n      \"features\": [\n        \"std\"\n      ],\n      \"capability_ceiling\": [\n        \"Fail\",\n        \"Net\"\n      ],\n      \"required_capabilities\": [\n        \"Fail\",\n        \"Net\"\n      ],\n      \"forbid_unsafe_ffi\": true,\n      \"is_root\": false\n    }\n  },\n  \"system_packages\": {\n    \"zlib\": \"1.2.13\"\n  },\n  \"dependencies\": [\n    {\n      \"dependent\": \"@acme/app\",\n      \"dependency\": \"@acme/lib\",\n      \"requirement\": \"^1.2\",\n      \"allowed_capabilities\": [\n        \"Fail\",\n        \"Net\"\n      ],\n      \"requested_features\": [\n        \"std\"\n      ]\n    }\n  ],\n  \"system_dependencies\": [\n    {\n      \"package\": \"@acme/app\",\n      \"system\": \"zlib\",\n      \"requirement\": \"^1.2\"\n    }\n  ],\n  \"unused_packages\": [\n    \"@acme/unused\"\n  ],\n  \"unused_system_packages\": [\n    \"libc\"\n  ]\n}\n",
        stderr: "",
    },
    Answer {
        args: &["graph", "valid.lock", "--package", "@acme/lib"],
        code: 0,
        stdout: "Package graph (declared metadata; dependencies)\nfocus: @acme/lib\nCapability requirements describe the full validated snapshot, including when filtered.\n@acme/lib 1.2.0\n  features: [std]\n  declared ceiling: [Fail, Net]\n  required capabilities: [Fail, Net]\n  forbid unsafe FFI: true\nDependency constraints (dependent -> dependency):\nUnreachable packages excluded: @acme/unused\nUnused native selections excluded: [libc]\n",
        stderr: "",
    },
    Answer {
        args: &["graph", "valid.lock", "--package", "@acme/unused", "--json"],
        code: 1,
        stdout: "{\n  \"error\": {\n    \"diagnostics\": [],\n    \"kind\": \"unknown_package\",\n    \"message\": \"package '@acme/unused' is not reachable from the snapshot roots\"\n  },\n  \"schema_version\": 1,\n  \"status\": \"error\"\n}\n",
        stderr: "vesper: package '@acme/unused' is not reachable from the snapshot roots\n",
    },
    Answer {
        args: &["graph", "invalid.lock"],
        code: 1,
        stdout: "",
        stderr: "vesper: invalid snapshot: 1 validation diagnostic(s)\n",
    },
    Answer {
        args: &["graph", "invalid.lock", "--json"],
        code: 1,
        stdout: "{\n  \"error\": {\n    \"diagnostics\": [\n      {\n        \"code\": \"version_mismatch\",\n        \"message\": \"1.0.0 does not satisfy ^9\",\n        \"package\": \"@acme/app\",\n        \"subject\": \"root\"\n      }\n    ],\n    \"kind\": \"invalid_snapshot\",\n    \"message\": \"invalid snapshot: 1 validation diagnostic(s)\"\n  },\n  \"schema_version\": 1,\n  \"status\": \"error\"\n}\n",
        stderr: "vesper: invalid snapshot: 1 validation diagnostic(s)\n",
    },
];

/// The x86-64 Linux triple, and the others `build --lib` targets here.
const X86_64_LINUX: &str = "x86_64-unknown-linux-gnu";
const AARCH64_LINUX: &str = "aarch64-unknown-linux-gnu";
const RISCV64_LINUX: &str = "riscv64gc-unknown-linux-gnu";
/// `e_machine` of an ELF object: its offset and the values per architecture.
const ELF_MACHINE_OFFSET: usize = 18;
const EM_X86_64: u16 = 62;
const EM_AARCH64: u16 = 183;
const EM_RISCV: u16 = 243;
/// `e_machine` of an object built for the host (no `--target`).
#[cfg(target_arch = "aarch64")]
const EM_HOST: u16 = EM_AARCH64;
#[cfg(not(target_arch = "aarch64"))]
const EM_HOST: u16 = EM_X86_64;
/// The export ABI a library without and with generic instances reports.
const ABI_PLAIN: &str = "vesper.native.export-abi/1";
const ABI_INSTANCES: &str = "vesper.native.export-abi/2";

const GENERIC_SOURCE: &str = "pub fn id[T](sink x: T) -> T { x }\npub fn one() -> i64 { 1 }\n";
const DIRECTIVE_SOURCE: &str = "// @export instance id[u8]\npub fn id[T](sink x: T) -> T { x }\n";
const SCALAR_SOURCE: &str = "pub fn one() -> i64 { 1 }\n";
const FLOAT_SOURCE: &str =
    "pub fn f(x: f64) -> f64 { floor(x) + sqrt(x) }\npub fn g(x: f64) -> f64 { trunc(x) }\n";
const LOOPS_SOURCE: &str = "pub fn sum(n: i64) -> i64 {\n    let mut t = 0;\n    for i in 0..n {\n        if i == 7 {\n            return t;\n        }\n        t = wrapping_add(t, i);\n    }\n    t\n}\n";

/// What a `build --lib` of a probe must do.
enum LibOutcome {
    /// Builds an object for `machine` whose interface exports these functions.
    Built {
        machine: u16,
        abi: &'static str,
        exports: &'static [&'static str],
    },
    /// Fails with this message.
    Refused(&'static str),
}

struct LibCase {
    name: &'static str,
    source: &'static str,
    /// `--target` (the host's when `None`) and the other flags.
    target: Option<&'static str>,
    flags: &'static [&'static str],
    outcome: LibOutcome,
}

fn lib_cases() -> Vec<LibCase> {
    use LibOutcome::{Built, Refused};
    let x86 = |abi, exports| Built {
        machine: EM_X86_64,
        abi,
        exports,
    };
    let host = |abi, exports| Built {
        machine: EM_HOST,
        abi,
        exports,
    };
    vec![
        LibCase {
            name: "generic without an instance",
            source: GENERIC_SOURCE,
            target: Some(X86_64_LINUX),
            flags: &[],
            outcome: Refused(
                "vesper: cannot export generic function 'id'; name an instance with `// @export instance id[..]` or --instance\n",
            ),
        },
        LibCase {
            name: "one instance",
            source: GENERIC_SOURCE,
            target: Some(X86_64_LINUX),
            flags: &["--instance", "id[u64]"],
            outcome: x86(ABI_INSTANCES, &["id__u64", "one"]),
        },
        LibCase {
            name: "named and unnamed instances",
            source: GENERIC_SOURCE,
            target: Some(X86_64_LINUX),
            flags: &["--instance", "wide=id[i64]", "--instance", "id[u8]"],
            outcome: x86(ABI_INSTANCES, &["id__u8", "one", "wide"]),
        },
        LibCase {
            name: "directive instance",
            source: DIRECTIVE_SOURCE,
            target: Some(X86_64_LINUX),
            flags: &[],
            outcome: x86(ABI_INSTANCES, &["id__u8"]),
        },
        LibCase {
            name: "directive and flag instances",
            source: DIRECTIVE_SOURCE,
            target: Some(X86_64_LINUX),
            flags: &["--instance", "id[u64]"],
            outcome: x86(ABI_INSTANCES, &["id__u64", "id__u8"]),
        },
        LibCase {
            name: "generic instance without optimization",
            source: GENERIC_SOURCE,
            target: None,
            flags: &["--no-opt", "--instance", "id[u64]"],
            outcome: host(ABI_INSTANCES, &["id__u64", "one"]),
        },
        LibCase {
            name: "host target",
            source: SCALAR_SOURCE,
            target: None,
            flags: &[],
            outcome: host(ABI_PLAIN, &["one"]),
        },
        LibCase {
            name: "aarch64 target",
            source: SCALAR_SOURCE,
            target: Some(AARCH64_LINUX),
            flags: &[],
            outcome: Built {
                machine: EM_AARCH64,
                abi: ABI_PLAIN,
                exports: &["one"],
            },
        },
        LibCase {
            name: "riscv64 target",
            source: SCALAR_SOURCE,
            target: Some(RISCV64_LINUX),
            flags: &[],
            outcome: Built {
                machine: EM_RISCV,
                abi: ABI_PLAIN,
                exports: &["one"],
            },
        },
        LibCase {
            name: "sse4.1 rounding",
            source: FLOAT_SOURCE,
            target: Some(X86_64_LINUX),
            flags: &["--target-features", "sse4.1"],
            outcome: x86(ABI_PLAIN, &["f", "g"]),
        },
        LibCase {
            name: "unknown target features change nothing",
            source: FLOAT_SOURCE,
            target: Some(X86_64_LINUX),
            flags: &["--target-features", "avx2,sse4.1,bogus,popcnt"],
            outcome: x86(ABI_PLAIN, &["f", "g"]),
        },
        LibCase {
            name: "aarch64 features",
            source: FLOAT_SOURCE,
            target: Some(AARCH64_LINUX),
            flags: &["--target-features", "lse,paca,fp16,avx2"],
            outcome: Built {
                machine: EM_AARCH64,
                abi: ABI_PLAIN,
                exports: &["f", "g"],
            },
        },
        LibCase {
            name: "unoptimized loops with features",
            source: LOOPS_SOURCE,
            target: Some(X86_64_LINUX),
            flags: &["--no-opt", "--target-features", "sse4.1"],
            outcome: x86(ABI_PLAIN, &["sum"]),
        },
    ]
}

/// `build --lib` of one probe: the object, interface and stdout, or the
/// failure.
fn build_probe(dir: &Path, case: &LibCase) -> (Output, Vec<u8>, String) {
    let input = dir.join("probe.ves");
    fs::write(&input, case.source).unwrap();
    let (object, interface) = (dir.join("probe.o"), dir.join("probe.json"));
    let _ = fs::remove_file(&object);
    let _ = fs::remove_file(&interface);
    let mut command = vesper_in(dir);
    command.args(["build", "--lib", "--lib-name", "probe"]);
    if let Some(target) = case.target {
        command.args(["--target", target]);
    }
    let output = command
        .args(case.flags)
        .arg(&input)
        .arg("-o")
        .arg(&object)
        .arg("--interface")
        .arg(&interface)
        .output()
        .unwrap();
    (
        output,
        fs::read(&object).unwrap_or_default(),
        fs::read_to_string(&interface).unwrap_or_default(),
    )
}

/// `build --lib` under each option set: the target picks the object's
/// architecture, `--instance` and `@export instance` pick the exported
/// functions and the ABI, `--target-features` and `--no-opt` build, and a
/// generic function without an instance is refused. A build repeated gives the
/// same bytes.
#[test]
fn lib_build_options_pick_target_exports_and_abi() {
    let scratch = Scratch::new("lib-options");
    for case in lib_cases() {
        let (output, object, interface) = build_probe(&scratch.0, &case);
        let (output_again, object_again, interface_again) = build_probe(&scratch.0, &case);
        assert_eq!(object, object_again, "{}: object differs", case.name);
        assert_eq!(interface, interface_again, "{}: interface", case.name);
        assert_eq!(output.stderr, output_again.stderr, "{}", case.name);
        match case.outcome {
            LibOutcome::Refused(message) => {
                assert_eq!(output.status.code(), Some(REFUSED), "{}", case.name);
                assert_eq!(stderr(&output), message, "{}", case.name);
                assert!(object.is_empty() && interface.is_empty(), "{}", case.name);
            }
            LibOutcome::Built {
                machine,
                abi,
                exports,
            } => {
                assert!(output.status.success(), "{}: {output:?}", case.name);
                let at = ELF_MACHINE_OFFSET;
                assert_eq!(
                    u16::from_le_bytes([object[at], object[at + 1]]),
                    machine,
                    "{}",
                    case.name
                );
                let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
                let summary = format!("({} exported function(s), {abi})", exports.len());
                assert!(stdout.contains(&summary), "{}: {stdout}", case.name);
                let json: serde_json::Value = serde_json::from_str(&interface).unwrap();
                assert_eq!(json["abi"], abi, "{}", case.name);
                let mut names: Vec<&str> = json["functions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|function| function["name"].as_str().unwrap())
                    .collect();
                names.sort_unstable();
                assert_eq!(names, exports, "{}", case.name);
            }
        }
    }
}
