//! `vesper build --target riscv64imac-unknown-none-elf|aarch64-unknown-none`
//! (#592, wave nine lane 15 part 1): the CLI writes the image
//! `native::freestanding::build_image` links for the same checked world, and
//! rejects the options a freestanding image has no use for. QEMU boots of
//! the CLI's images run when the emulator exists (set
//! `VESPER_REQUIRE_QEMU=1` to make a missing QEMU a failure).

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use vesper::native::freestanding::{
    self as fs, FreestandingTarget, ImageOptions, command::DEFAULT_OUTPUT, command::UNUSED_FLAGS,
};
use vesper::{check, optimize, packages, parser, runtime::Runtime};

const CHECKED_SUM: &str = include_str!("fixtures/freestanding/checked_sum.ves");

/// Programs the CLI builds, booted under QEMU when it exists.
const PROGRAMS: &[(&str, &str)] = &[
    ("scalar", "fn main() -> i64 { 2 + 3 * 4 }"),
    ("bool", "fn main() -> bool { 3 > 2 }"),
    (
        "enum",
        "fn make(x: i64) -> Option[i64] { if x > 0 { Some(x) } else { None } } fn main() -> i64 { match make(42) { Some(v) => v, None => 0, } }",
    ),
    ("checked_sum", CHECKED_SUM),
];

/// A source with a second entry the CLI can name with `--entry`.
const TWO_ENTRIES: &str = "fn answer() -> u32 { 42 } fn main() -> i64 { 0 - 1 }";

/// An entry `build_image` rejects: freestanding entries take no parameters.
const WITH_PARAMETER: &str = "fn main(x: i64) -> i64 { x }";

/// How long one QEMU boot may take.
const BOOT_TIMEOUT: Duration = Duration::from_secs(60);
const BOOT_POLL: Duration = Duration::from_millis(20);

/// A scratch directory removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-freestanding-rest-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn source(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(format!("{name}.ves"));
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn vesper(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vesper"))
        .current_dir(dir)
        .env("VESPER_BUILD_UI", "simple")
        .args(args)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The world `vesper build` hands the image builder: checked, then (unless
/// `--no-opt`) rewritten by the AST optimizer and checked again.
fn cli_world(module: vesper::ast::Module, optimize_ast: bool) -> check::World {
    let mut module = module;
    let c = check::check(&module);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    if optimize_ast && optimize::optimize(&mut module, &c.expression_types) {
        let again = check::check(&module);
        assert!(again.diagnostics.is_empty(), "{:?}", again.diagnostics);
        return again.world;
    }
    c.world
}

fn source_world(source: &str, optimize_ast: bool) -> check::World {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    cli_world(p.module, optimize_ast)
}

fn expected_elf(
    world: &check::World,
    entry: &str,
    target: FreestandingTarget,
    opt: bool,
) -> Vec<u8> {
    let options = ImageOptions {
        optimize: opt,
        ..ImageOptions::new(target)
    };
    fs::build_image(world, entry, &options).unwrap().elf
}

fn summary(path: &Path, target: FreestandingTarget, world: &check::World, entry: &str) -> String {
    let image = fs::build_image(world, entry, &ImageOptions::new(target)).unwrap();
    format!(
        "built {} ({target} image for {}, entry {:#x})\n",
        path.display(),
        image.board.name,
        image.entry_address
    )
}

#[test]
fn build_writes_the_image_build_image_links() {
    for target in FreestandingTarget::ALL {
        let dir = Scratch::new(&format!("image-{}", target.triple()));
        for (name, source) in PROGRAMS {
            let input = dir.source(name, source);
            let out = dir.0.join(format!("{name}.elf"));
            let run = vesper(
                &dir.0,
                &[
                    "build",
                    "--target",
                    target.triple(),
                    "-o",
                    out.to_str().unwrap(),
                    input.to_str().unwrap(),
                ],
            );
            assert!(
                run.status.success(),
                "{name} on {target}: {}",
                text(&run.stderr)
            );
            let world = source_world(source, true);
            assert_eq!(text(&run.stdout), summary(&out, target, &world, "main"));
            assert_eq!(
                std::fs::read(&out).unwrap(),
                expected_elf(&world, "main", target, true),
                "{name} on {target}"
            );
        }
    }
}

#[test]
fn no_opt_builds_the_unoptimized_image() {
    for target in FreestandingTarget::ALL {
        let dir = Scratch::new(&format!("no-opt-{}", target.triple()));
        let input = dir.source("sum", CHECKED_SUM);
        let out = dir.0.join("sum.elf");
        let run = vesper(
            &dir.0,
            &[
                "build",
                "--no-opt",
                "--target",
                target.triple(),
                "-o",
                out.to_str().unwrap(),
                input.to_str().unwrap(),
            ],
        );
        assert!(run.status.success(), "{target}: {}", text(&run.stderr));
        let world = source_world(CHECKED_SUM, false);
        assert_eq!(
            std::fs::read(&out).unwrap(),
            expected_elf(&world, "main", target, false),
            "{target}"
        );
    }
}

#[test]
fn entry_and_default_output() {
    for target in FreestandingTarget::ALL {
        let dir = Scratch::new(&format!("entry-{}", target.triple()));
        let input = dir.source("two", TWO_ENTRIES);
        let run = vesper(
            &dir.0,
            &[
                "build",
                "--target",
                target.triple(),
                "--entry",
                "answer",
                input.to_str().unwrap(),
            ],
        );
        assert!(run.status.success(), "{target}: {}", text(&run.stderr));
        let world = source_world(TWO_ENTRIES, true);
        assert_eq!(
            text(&run.stdout),
            summary(Path::new(DEFAULT_OUTPUT), target, &world, "answer")
        );
        assert_eq!(
            std::fs::read(dir.0.join(DEFAULT_OUTPUT)).unwrap(),
            expected_elf(&world, "answer", target, true),
            "{target}"
        );
    }
}

#[test]
fn a_package_builds_like_its_assembled_module() {
    let target = FreestandingTarget::Riscv64Imac;
    let dir = Scratch::new("package");
    std::fs::write(
        dir.0.join("Loom.toml"),
        "[package]\nname = \"@local/bare\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.0.join("src")).unwrap();
    std::fs::write(dir.0.join("src/main.ves"), CHECKED_SUM).unwrap();
    let out = dir.0.join("bare.elf");
    let run = vesper(
        &dir.0,
        &[
            "build",
            "--target",
            target.triple(),
            "-o",
            out.to_str().unwrap(),
            dir.0.to_str().unwrap(),
        ],
    );
    assert!(run.status.success(), "{}", text(&run.stderr));
    let assembled = packages::load(&dir.0).unwrap();
    assert!(assembled.ok(), "{:?}", assembled.diagnostics);
    let world = cli_world(assembled.module, true);
    assert_eq!(
        std::fs::read(&out).unwrap(),
        expected_elf(&world, "main", target, true)
    );
}

#[test]
fn options_a_freestanding_image_does_not_use_are_rejected() {
    let dir = Scratch::new("flags");
    let input = dir.source("scalar", PROGRAMS[0].1);
    let input = input.to_str().unwrap();
    let out = dir.0.join("never.elf");
    let flags: &[&[&str]] = &[
        &["--tee"],
        &["--verify=stack"],
        &["--verify-stack"],
        &["--linker", "clang"],
        &["--link-search", "."],
        &["--target-features", "zbb"],
    ];
    for target in FreestandingTarget::ALL {
        for extra in flags {
            let mut args = vec!["build", "--target", target.triple()];
            args.extend_from_slice(extra);
            args.extend(["-o", out.to_str().unwrap(), input]);
            let run = vesper(&dir.0, &args);
            assert!(!run.status.success(), "{extra:?} on {target}");
            assert_eq!(
                text(&run.stderr),
                format!("vesper: {UNUSED_FLAGS}\n"),
                "{extra:?} on {target}"
            );
            assert!(!out.exists(), "{extra:?} on {target} wrote an image");
        }
    }
}

#[test]
fn a_rejected_entry_is_the_typed_error_and_writes_nothing() {
    let dir = Scratch::new("entry-error");
    let input = dir.source("param", WITH_PARAMETER);
    let world = source_world(WITH_PARAMETER, true);
    for target in FreestandingTarget::ALL {
        let out = dir.0.join("never.elf");
        let run = vesper(
            &dir.0,
            &[
                "build",
                "--target",
                target.triple(),
                "-o",
                out.to_str().unwrap(),
                input.to_str().unwrap(),
            ],
        );
        assert!(!run.status.success(), "{target}");
        let error = fs::build_image(&world, "main", &ImageOptions::new(target)).unwrap_err();
        assert_eq!(text(&run.stderr), format!("vesper: {error}\n"), "{target}");
        assert!(!out.exists(), "{target} wrote an image");
    }
}

// --- gated: QEMU -------------------------------------------------------------

fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(program))
        .find(|p| p.is_file())
}

fn qemu(target: FreestandingTarget) -> Option<PathBuf> {
    let (program, _) = fs::qemu_command(target, "");
    let found = which(program);
    if found.is_none() {
        assert!(
            std::env::var_os("VESPER_REQUIRE_QEMU").is_none(),
            "{program} is required but was not found"
        );
        eprintln!("{program} not found: QEMU boot not exercised for {target}");
    }
    found
}

/// Boot `elf` and return `(UART output, exit status)`.
fn boot(qemu: &Path, target: FreestandingTarget, elf: &Path) -> (String, i32) {
    let (_, args) = fs::qemu_command(target, elf.to_str().unwrap());
    let mut child = Command::new(qemu)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + BOOT_TIMEOUT;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let out = child.wait_with_output().unwrap();
            let stdout = text(&out.stdout);
            let code = status
                .code()
                .unwrap_or_else(|| panic!("QEMU killed: {stdout}"));
            return (stdout, code);
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            let out = child.wait_with_output().unwrap();
            panic!("QEMU timed out: {}", text(&out.stdout));
        }
        std::thread::sleep(BOOT_POLL);
    }
}

#[test]
fn qemu_boots_of_cli_images_match_the_evaluator() {
    for target in FreestandingTarget::ALL {
        let Some(qemu) = qemu(target) else { continue };
        let dir = Scratch::new(&format!("boot-{}", target.triple()));
        for (name, source) in PROGRAMS {
            let input = dir.source(name, source);
            let out = dir.0.join(format!("{name}.elf"));
            let run = vesper(
                &dir.0,
                &[
                    "build",
                    "--target",
                    target.triple(),
                    "-o",
                    out.to_str().unwrap(),
                    input.to_str().unwrap(),
                ],
            );
            assert!(
                run.status.success(),
                "{name} on {target}: {}",
                text(&run.stderr)
            );
            let world = source_world(source, false);
            let expected = Runtime::new(&world)
                .run("main", vec![])
                .unwrap()
                .to_string();
            let (uart, status) = boot(&qemu, target, &out);
            assert_eq!(
                uart,
                format!("vesper: main() = {expected}\n"),
                "{name} on {target}"
            );
            assert_eq!(status, 0, "{name} on {target}: {uart}");
        }
    }
}
