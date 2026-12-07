//! The front-end passes the Vesper driver runs itself (hd_step group 2,
//! #1893, packages/vesper-driver-front/src/front.ves): `--emit cst`, the parse the Rust
//! session's later passes read and the report of its syntax errors, for a
//! standalone source. The hybrid and the default compiler run
//! `emit --emit cst` (to stdout and to a file) and `check` over every
//! `.ves` file of the repository's corpus (examples/, tests/, the Vesper
//! packages and the crates' Vesper ports) plus a few sources written for
//! the dump's and the report's edge cases, and must agree on exit status,
//! stdout, stderr and the file written.
//!
//! `VESPER_DRIVER_FRONT_STRIDE=<n>` runs every n-th file (default 1), and
//! `VESPER_DRIVER_INTERFACE_STRIDE=<n>` every n-th source and package of the
//! interface export (default 1).
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[path = "support/reference_encoders.rs"]
mod reference_encoders;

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

/// The default compiler, as in tests/driver.rs.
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

/// Sources for the dump's edge cases: long tokens cut at a char boundary,
/// escapes in the token text, non-ASCII, syntax errors (the driver's
/// report, or the session's when the port refuses or the source has
/// sugar) and source sugar (the session's expansion).
const PROGRAMS: &[(&str, &str)] = &[
    (
        "legacy_macro_migration.ves",
        r#"sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }
copy struct Marker { value: i64 }
fn plain(in value: i64) -> i64 { value }
macro answer($x:expr)->expr{quote{plain($x)}}
test {
    fn extra() -> i64 { answer!(42) }
}
fn main() -> i64 { 1 .+ answer!(42) }"#,
    ),
    (
        "hir_literals.ves",
        r#"fn decimal() -> f64 { 1.0000000000000002 }
fn asymmetric_midpoint() -> f64 { 5.9604644775390625e-8 }
fn even_midpoint() -> f64 { 2.98023223876953125e-8 }
fn wide() -> u128 { 340282366920938463463374607431768211455u128 }
fn escaped() -> String { "a\t\"é" }
fn main() -> i64 { 42 }
"#,
    ),
    (
        "tests_block.ves",
        "fn add(a: i64, b: i64) -> i64 {\n    a + b\n}\ntest {\n    @test\n    fn adds() {\n        assert(add(1, 2) == 3);\n    }\n}\nfn main() -> i64 {\n    add(1, 2)\n}\n",
    ),
    (
        "tests_nested.ves",
        "test {\n    test {\n        fn t() {}\n    }\n}\nfn main() -> i64 {\n    0\n}\n",
    ),
    (
        "tests_unclosed.ves",
        "fn main() -> i64 {\n    0\n}\ntest {\n    fn t() -> i64 { missing }\n",
    ),
    (
        "tests_sugar.ves",
        "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\ntest {\n    fn t() -> i64 {\n        1 .+ 2\n    }\n}\nfn main() -> i64 {\n    1 .+ 42\n}\n",
    ),
    (
        "long_tokens.ves",
        "fn main() -> i64 {\n    let a_very_long_identifier_name_here = 1;\n    let s = \"tab\\there \\\"quoted\\\" and 'single' and more\";\n    a_very_long_identifier_name_here\n}\n",
    ),
    (
        "unicode.ves",
        "// héllo wörld ✓ — a comment with multibyte chars at the cut point\n// 12345678901234567890é✓✓✓✓\nfn main() -> i64 {\n    let s = \"ünïcödé ✓ \\u{7f} text that is long enough\";\n    0\n}\n",
    ),
    (
        "controls.ves",
        "fn main() -> i64 {\n\t// a tab-indented comment\r\n    0\r\n}\r\n",
    ),
    ("empty.ves", ""),
    ("syntax.ves", "fn main( -> i64 {\n"),
    // Syntax errors the driver reports itself (#1893): several, a
    // lexer error, CRLF lines and multibyte text under the labels.
    (
        "syntax_many.ves",
        "fn a( -> i64 { 1 }\nfn b() -> { 2 }\nstruct S { x: }\n",
    ),
    (
        "syntax_lex.ves",
        "fn main() -> i64 {\n    let s = \"open;\n}\n",
    ),
    (
        "syntax_crlf.ves",
        "fn main() -> i64 {\r\n    let = 1;\r\n}\r\n",
    ),
    (
        "syntax_unicode.ves",
        "// ünïcödé ✓\nfn main() -> i64 {\n    let ✓ = 1;\n    0\n}\n",
    ),
    // A line separator the diagnostic port refuses (the driver prints the
    // raw fallback).
    ("syntax_vt.ves", "fn main( -> i64 {\x0b\n}\n"),
    // A sugar rule whose expansion does not parse.
    (
        "sugar_template_syntax.ves",
        "sugar bad_tpl: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b + } }\nfn main() -> i64 {\n    1 .+ 42\n}\n",
    ),
    // A syntax error in a source with sugar (the expansion's error).
    (
        "sugar_syntax.ves",
        "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\nfn main( -> i64 {\n    1 .+ 42\n}\n",
    ),
    (
        "forge_expansion_failure.ves",
        "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\nmacro bad()->expr{quote{missing()}}\nfn main() -> i64 { 1 .+ bad!() }\n",
    ),
    ("semantic.ves", "fn main() -> i64 {\n    nope\n}\n"),
    (
        "sugar.ves",
        "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\nfn main() -> i64 {\n    1 .+ 42\n}\n",
    ),
];

fn ves_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            if name != "target" && !name.starts_with('.') {
                ves_files(&path, out);
            }
        } else if name.ends_with(".ves") {
            out.push(path);
        }
    }
}

/// Whether a source declares sugar at the top level.
fn declares_sugar(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| {
        text.lines()
            .any(|l| l.starts_with("sugar ") || l.starts_with("pub sugar "))
    })
}

fn corpus(root: &Path) -> Vec<PathBuf> {
    let mut files = vec![];
    for dir in ["examples", "tests", "packages"] {
        ves_files(&root.join(dir), &mut files);
    }
    if let Ok(crates) = std::fs::read_dir(root.join("crates")) {
        let mut crates: Vec<_> = crates.flatten().map(|e| e.path()).collect();
        crates.sort();
        for c in crates {
            ves_files(&c.join("vesper"), &mut files);
        }
    }
    files
}

fn run(compiler: &Path, cwd: &Path, args: &[String], out: &Path) -> (Output, Option<Vec<u8>>) {
    let _ = std::fs::remove_file(out);
    let mut command = Command::new(compiler);
    reference_encoders::select(&mut command);
    let output = command
        .current_dir(cwd)
        .env_remove("VESPER_HYBRID_STATS")
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("{}: {e}", compiler.display()));
    let written = std::fs::read(out).ok();
    let _ = std::fs::remove_file(out);
    (output, written)
}

#[test]
fn front_passes_match_the_default_compiler() {
    let root = repository();
    let default = default_compiler();
    let hybrid = hybrid();
    let scratch = std::env::temp_dir().join(format!("vesper-driver-front-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let mut inputs = vec![];
    for (name, text) in PROGRAMS {
        let path = scratch.join(name);
        std::fs::write(&path, text).unwrap();
        inputs.push((path, true));
    }
    // Over the 1 MiB byte budget (#1893): E0003, printed raw; once plain
    // and once after a sugar declaration and a multibyte character.
    for (name, head) in [
        ("oversize.ves", "fn main() -> i64 {\n    0\n}\n"),
        (
            "oversize_sugar.ves",
            "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\n// é\nfn main() -> i64 {\n    1 .+ 42\n}\n",
        ),
        // `macro` in a comment only: no Forge macro declaration, so the
        // driver reports the expansion's E0003 itself.
        (
            "oversize_sugar_macro_comment.ves",
            "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\n// macro\nfn main() -> i64 {\n    1 .+ 42\n}\n",
        ),
    ] {
        let path = scratch.join(name);
        std::fs::write(&path, oversize(head)).unwrap();
        inputs.push((path, true));
    }
    let stride: usize = std::env::var("VESPER_DRIVER_FRONT_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .max(1);
    for (i, path) in corpus(&root).into_iter().enumerate() {
        if i % stride == 0 {
            // `check` over examples/ and tests/ only: the packages' files
            // need their package to check. A package file that declares
            // sugar checks on its own too, through the sugar expansion the
            // driver parses (#1893).
            let check = path.starts_with(root.join("examples"))
                || path.starts_with(root.join("tests"))
                || declares_sugar(&path);
            inputs.push((path, check));
        }
    }
    let out = scratch.join("out.txt");
    let missing = scratch.join("missing").join("out.txt");
    let mut cases = 0usize;
    let mut differences = vec![];
    for (input, check) in &inputs {
        let input = input.display().to_string();
        let mut sets: Vec<Vec<String>> = vec![
            vec!["emit".into(), "--emit".into(), "cst".into(), input.clone()],
            vec![
                "emit".into(),
                "--emit".into(),
                "cst".into(),
                "-o".into(),
                out.display().to_string(),
                input.clone(),
            ],
        ];
        if *check {
            sets.push(vec!["check".into(), input.clone()]);
            sets.push(vec!["check".into(), "--json".into(), input.clone()]);
            // `--include-tests`: `parse_for_tests` and the sugar expansion
            // with test blocks (#1893).
            sets.push(vec![
                "check".into(),
                "--include-tests".into(),
                input.clone(),
            ]);
            sets.push(vec![
                "check".into(),
                "--json".into(),
                "--include-tests".into(),
                input.clone(),
            ]);
            // `--no-opt`: the AST optimizer swap folds some programs
            // differently from Rust's on main too (tests/fixtures/
            // wide_literals.ves), which is not the parse this checks.
            sets.push(vec![
                "emit".into(),
                "--emit".into(),
                "hir".into(),
                "--no-opt".into(),
                input.clone(),
            ]);
        }
        if inputs.len() < 64 || cases == 0 {
            sets.push(vec![
                "emit".into(),
                "--emit".into(),
                "cst".into(),
                "-o".into(),
                missing.display().to_string(),
                input.clone(),
            ]);
        }
        for args in sets {
            cases += 1;
            let (d, dw) = run(&default, &root, &args, &out);
            let (h, hw) = run(&hybrid, &root, &args, &out);
            if d.status.code() != h.status.code()
                || d.stdout != h.stdout
                || d.stderr != h.stderr
                || dw != hw
            {
                differences.push(format!(
                    "{args:?}: status {:?}/{:?}\n--- default stderr\n{}\n--- hybrid stderr\n{}",
                    d.status.code(),
                    h.status.code(),
                    String::from_utf8_lossy(&d.stderr),
                    String::from_utf8_lossy(&h.stderr),
                ));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    println!(
        "flip-gate differential differences={} cases={cases}",
        differences.len()
    );
    assert!(
        differences.is_empty(),
        "{} of {cases} cases differ:\n{}",
        differences.len(),
        differences.join("\n\n")
    );
}

/// Sources that are not UTF-8 (a stray byte, a truncated sequence, an
/// overlong form, a surrogate, a code point past U+10FFFF): the Vesper
/// driver checks the bytes it read, and `check`, `emit --emit cst` and `emit
/// --emit ir` report `fs::read_to_string`'s error as the default compiler
/// does, with the same status, stdout and stderr.
#[test]
fn non_utf8_sources_match_the_default_compiler() {
    const BODY: &[u8] = b"fn main() -> i64 { 42 }\n";
    const BAD_TAILS: &[&[u8]] = &[
        b"// \xff\n",
        b"// \xe2\x82\n",
        b"// \xc0\xaf\n",
        b"// \xed\xa0\x80\n",
        b"// \xf4\x90\x80\x80\n",
    ];
    let default = default_compiler();
    let hybrid = hybrid();
    let scratch = std::env::temp_dir().join(format!("vesper-driver-utf8-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    for (n, tail) in BAD_TAILS.iter().enumerate() {
        let path = scratch.join(format!("bad{n}.ves"));
        std::fs::write(&path, [BODY, tail].concat()).unwrap();
        let path = path.to_str().unwrap().to_owned();
        for args in [
            vec!["check".to_owned(), path.clone()],
            vec!["emit".into(), "--emit".into(), "cst".into(), path.clone()],
            vec!["emit".into(), "--emit".into(), "ir".into(), path.clone()],
        ] {
            let out = scratch.join("out");
            let (d, _) = run(&default, &scratch, &args, &out);
            let (h, _) = run(&hybrid, &scratch, &args, &out);
            assert_eq!(h.status.code(), d.status.code(), "{args:?}");
            assert_eq!(h.stdout, d.stdout, "{args:?}");
            let message = String::from_utf8_lossy(&h.stderr);
            assert!(
                message.contains("stream did not contain valid UTF-8"),
                "{args:?}: {message}"
            );
            assert_eq!(h.stderr, d.stderr, "{args:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
}

/// The passes the session ran (`VESPER_HYBRID_STATS=1`).
fn passes(args: &[&str]) -> u64 {
    passes_with(args, "all")
}

fn passes_with(args: &[&str], swaps: &str) -> u64 {
    let output = Command::new(hybrid())
        .current_dir(repository())
        .env("VESPER_HYBRID_STATS", "1")
        .env("VESPER_HYBRID_SWAPS", swaps)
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
}

/// `head` padded with spaces past the parser's 1 MiB byte budget.
fn oversize(head: &str) -> String {
    const OVER_BUDGET: usize = (1 << 20) + 4096;
    format!("{head}{}\n", " ".repeat(OVER_BUDGET))
}

/// `--emit cst` of a standalone source runs no session pass (the driver
/// reads the file and checks it as UTF-8 itself, and decides whether the
/// input is a package, #1896), nor does the report of a syntax error, in
/// every swap set.
#[test]
fn emit_cst_runs_in_the_vesper_driver() {
    assert_eq!(
        passes(&["emit", "--emit", "cst", "examples/counter.ves"]),
        0
    );
    // A syntax error too (#1893): the driver reports it and dumps the
    // tree; and `check` reports it with no session pass.
    let scratch =
        std::env::temp_dir().join(format!("vesper-driver-front-cst-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let bad = scratch.join("bad.ves");
    std::fs::write(&bad, "fn main( -> i64 {\n").unwrap();
    let bad = bad.to_str().unwrap();
    assert_eq!(passes(&["emit", "--emit", "cst", bad]), 0);
    assert_eq!(passes(&["check", bad]), 0);
    assert_eq!(passes(&["check", "--json", bad]), 0);
    // Under `--include-tests` too, with test blocks parsed in the driver.
    assert_eq!(passes(&["check", "--include-tests", bad]), 0);
    // A source over the byte budget: the driver prints its E0003 raw, and
    // dumps its tree.
    let big = scratch.join("big.ves");
    std::fs::write(&big, oversize("fn main() -> i64 {\n    0\n}\n")).unwrap();
    assert_eq!(passes(&["check", big.to_str().unwrap()]), 0);
    assert_eq!(passes(&["emit", "--emit", "cst", big.to_str().unwrap()]), 0);
    // A line separator the diagnostics port refuses: the driver prints the
    // raw fallback with the renderer's reason (#1893).
    let vt = scratch.join("vt.ves");
    std::fs::write(&vt, "fn main( -> i64 {\x0b\n}\n").unwrap();
    let vt = vt.to_str().unwrap();
    assert_eq!(passes(&["check", vt]), 0);
    assert_eq!(passes(&["emit", "--emit", "cst", vt]), 0);
    // The sugar expansion's own error is reported by the driver too.
    let sugared = scratch.join("sugared.ves");
    std::fs::write(
        &sugared,
        "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\nfn main( -> i64 {\n    1 .+ 42\n}\n",
    )
    .unwrap();
    assert_eq!(passes(&["check", sugared.to_str().unwrap()]), 0);
    // A source whose sugar expands parses in the driver too (#1893): its
    // check runs the passes of the same program written without sugar.
    let expands = scratch.join("expands.ves");
    std::fs::write(
        &expands,
        "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\nfn main() -> i64 {\n    1 .+ 42\n}\n",
    )
    .unwrap();
    let plain = scratch.join("plain.ves");
    std::fs::write(&plain, "fn main() -> i64 {\n    42\n}\n").unwrap();
    assert_eq!(
        passes(&["check", expands.to_str().unwrap()]),
        passes(&["check", plain.to_str().unwrap()])
    );
    // The shipped compiler's gated set follows the same pass sequence.
    assert_eq!(
        passes_with(&["emit", "--emit", "cst", "examples/counter.ves"], "gated"),
        0
    );
    assert_eq!(passes_with(&["check", bad], "gated"), 0);
    let _ = std::fs::remove_dir_all(&scratch);
}

/// A failing stdout fails `--emit cst` with the write error, as in `cli()`.
#[cfg(target_os = "linux")]
#[test]
fn emit_cst_reports_stdout_write_errors() {
    let full = || std::fs::File::create("/dev/full").expect("open /dev/full");
    let run = |compiler: PathBuf| {
        Command::new(compiler)
            .current_dir(repository())
            .env_remove("VESPER_HYBRID_STATS")
            .args(["emit", "--emit", "cst", "examples/counter.ves"])
            .stdout(full())
            .output()
            .expect("run the compiler")
    };
    let d = run(default_compiler());
    let h = run(hybrid());
    assert_eq!(d.status.code(), Some(1));
    assert_eq!(d.status.code(), h.status.code());
    assert_eq!(d.stderr, h.stderr);
}

/// The package directories of the corpus: `packages/*` (and their nested
/// packages) and `crates/*/vesper`.
fn package_dirs(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        if dir.join("Loom.toml").is_file() && dir.join("src").is_dir() {
            out.push(dir.to_path_buf());
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if path.is_dir() && name != "src" && name != "target" && !name.starts_with('.') {
                walk(&path, out);
            }
        }
    }
    let mut dirs = vec![];
    walk(&root.join("packages"), &mut dirs);
    if let Ok(crates) = std::fs::read_dir(root.join("crates")) {
        let mut crates: Vec<_> = crates.flatten().map(|e| e.path()).collect();
        crates.sort();
        for c in crates {
            let v = c.join("vesper");
            if v.join("Loom.toml").is_file() {
                dirs.push(v);
            }
        }
    }
    dirs
}

/// `emit --emit interface` (interface.ves of modules/driver): the export
/// of every checkable standalone source and every package of the corpus,
/// to stdout (and to `-o` for the sources and one package), and the
/// package-name errors, as the default
/// compiler prints and writes them.
#[test]
fn interface_export_matches_the_default_compiler() {
    let root = repository();
    let default = default_compiler();
    let hybrid = hybrid();
    let scratch =
        std::env::temp_dir().join(format!("vesper-driver-interface-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let stride: usize = std::env::var("VESPER_DRIVER_INTERFACE_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .max(1);
    // Sources for the export's edge cases: generics, rows, effects,
    // projections, named payloads, arrows and escapes in names.
    let programs: &[(&str, &str)] = &[
        (
            "shapes.ves",
            "struct Pair[T, U] { b: U, a: T }\nenum Shape { Circle(f64), Square(f64), Dot }\nenum Opt2[T] { No, Yes(T) }\nfn area(in s: Shape) -> f64 { match s { Shape::Circle(r) => r, Shape::Square(w) => w, Shape::Dot => 0.0 } }\nfn wrap[T](sink x: T) -> Opt2[T] { Opt2::Yes(x) }\nfn pair(a: i64, b: bool) -> Pair[i64, bool] { Pair { b: b, a: a } }\nfn main() -> i64 { 0 }\n",
        ),
        (
            "effects.ves",
            "effect Ask[T] { fn ask() -> T; }\nlinear effect Once { fn go() -> i64; }\nfn asks() -> i64 eff [Ask[i64]] { Ask::ask() }\nfn both() -> i64 eff [Ask[bool], Ask[i64], Once] { Once::go() }\nfn main() -> i64 { 0 }\n",
        ),
        (
            "arrows.ves",
            "fn apply(f: fn(i64) -> i64, x: i64) -> i64 { f(x) }\nfn tuple(in t: (i64, bool)) -> () { () }\nfn main() -> i64 { 0 }\n",
        ),
    ];
    let mut inputs: Vec<(String, bool)> = vec![];
    for (name, text) in programs {
        let path = scratch.join(name);
        std::fs::write(&path, text).unwrap();
        inputs.push((path.display().to_string(), false));
    }
    for (i, path) in corpus(&root).into_iter().enumerate() {
        if i % stride == 0
            && (path.starts_with(root.join("examples")) || path.starts_with(root.join("tests")))
        {
            inputs.push((path.display().to_string(), false));
        }
    }
    for (i, dir) in package_dirs(&root).into_iter().enumerate() {
        if i % stride == 0 {
            inputs.push((dir.display().to_string(), true));
        }
    }
    let out = scratch.join("out.json");
    let mut cases = 0usize;
    let mut differences = vec![];
    let first = inputs[0].0.clone();
    let mut sets: Vec<Vec<String>> = vec![
        // No package name, and a malformed one.
        vec![
            "emit".into(),
            "--emit".into(),
            "interface".into(),
            first.clone(),
        ],
        vec![
            "emit".into(),
            "--emit".into(),
            "interface".into(),
            "--package".into(),
            "not a name".into(),
            first.clone(),
        ],
        vec![
            "emit".into(),
            "--emit".into(),
            "interface".into(),
            "--package".into(),
            "std/core".into(),
            first.clone(),
        ],
    ];
    let mut package_written = false;
    for (input, package) in &inputs {
        let mut args: Vec<String> = vec!["emit".into(), "--emit".into(), "interface".into()];
        if !package {
            args.extend(["--package".into(), "@t/x".into()]);
        }
        args.push(input.clone());
        sets.push(args.clone());
        // `-o` for the standalone sources and the first package only: a
        // package's check dominates the run.
        if *package && package_written {
            continue;
        }
        package_written |= *package;
        let mut to_file = args;
        to_file.splice(3..3, ["-o".to_string(), out.display().to_string()]);
        sets.push(to_file);
    }
    for args in sets {
        cases += 1;
        let (d, dw) = run(&default, &root, &args, &out);
        let (h, hw) = run(&hybrid, &root, &args, &out);
        if d.status.code() != h.status.code()
            || d.stdout != h.stdout
            || d.stderr != h.stderr
            || dw != hw
        {
            let (a, b) = if d.stdout != h.stdout {
                (d.stdout.clone(), h.stdout.clone())
            } else {
                (
                    dw.clone().unwrap_or_default(),
                    hw.clone().unwrap_or_default(),
                )
            };
            let at = a
                .iter()
                .zip(&b)
                .position(|(x, y)| x != y)
                .unwrap_or(a.len().min(b.len()));
            let from = at.saturating_sub(200);
            differences.push(format!(
                "{args:?}: status {:?}/{:?}\n--- default stderr\n{}\n--- hybrid stderr\n{}\n--- default output at {at}\n{}\n--- hybrid output\n{}",
                d.status.code(),
                h.status.code(),
                String::from_utf8_lossy(&d.stderr),
                String::from_utf8_lossy(&h.stderr),
                String::from_utf8_lossy(&a[from..(at + 200).min(a.len())]),
                String::from_utf8_lossy(&b[from.min(b.len())..(at + 200).min(b.len())]),
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    println!(
        "interface differential differences={} cases={cases}",
        differences.len()
    );
    assert!(
        differences.is_empty(),
        "{} of {cases} cases differ:\n{}",
        differences.len(),
        differences.join("\n\n")
    );
}
