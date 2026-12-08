//! The Vesper driver's package load (#1986): the driver reads the package
//! graph itself (packages/vesper-driver-front/src/load.ves, slice 2) and assembles it
//! with `@vesper/check-names-packages` (packages/vesper-driver-front/src/assemble.ves).
//! For every Loom package of the corpus (the loader's accept and reject
//! fixtures included), `vesper check` must print what the default compiler
//! prints, and at `VESPER_HYBRID_STATS=time` the loaded package must equal
//! `packages::load_for_target`'s (module, qualified names, diagnostics, and
//! for a graph the driver read, its sources, `.vsys` libraries and
//! objects).
//!
//! `VESPER_DRIVER_PACKAGES_STRIDE=n` checks every nth package (Bazel);
//! Cargo checks them all. The differential prints the line
//! `aspect ci flip-gate -- driver-load` reads (`flip-gate differential ...`).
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

/// Every Loom package directory under `examples/`, `packages/`, `crates/`
/// and `tests/fixtures/`, in path order.
fn corpus_packages(root: &Path) -> Vec<PathBuf> {
    fn find(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        if dir.join("Loom.toml").is_file() {
            out.push(dir.to_path_buf());
        }
        for path in entries {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if path.is_dir() && !name.starts_with('.') && name != "target" {
                find(&path, out);
            }
        }
    }
    let mut out = vec![];
    for dir in ["examples", "packages", "crates", "tests/fixtures"] {
        find(&root.join(dir), &mut out);
    }
    out
}

/// The source text of a `test` block (`test {`).
const TEST_BLOCK: &str = "test {";

/// Whether a `.ves` file of the package's own source directories (not its
/// nested packages) has a test block: the package is checked with
/// `--include-tests` too.
fn has_tests(package: &Path) -> bool {
    fn find(dir: &Path) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        entries.flatten().map(|e| e.path()).any(|path| {
            if path.is_dir() {
                !path.join("Loom.toml").is_file() && find(&path)
            } else {
                path.extension().is_some_and(|x| x == "ves")
                    && std::fs::read_to_string(&path).is_ok_and(|t| t.contains(TEST_BLOCK))
            }
        })
    }
    std::fs::read_dir(package).is_ok_and(|entries| {
        entries.flatten().map(|e| e.path()).any(|path| {
            path.is_dir()
                && path
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("src"))
                && find(&path)
        })
    })
}

fn run(compiler: &Path, cwd: &Path, args: &[&str], stats: Option<&str>) -> Output {
    let mut c = Command::new(compiler);
    c.current_dir(cwd)
        .args(args)
        .env_remove("VESPER_HYBRID_STATS");
    if let Some(level) = stats {
        c.env("VESPER_HYBRID_STATS", level);
    }
    c.output()
        .unwrap_or_else(|e| panic!("{}: {e}", compiler.display()))
}

/// The hybrid's `VESPER_HYBRID_STATS` report lines and the rest of stderr.
fn split_report(stderr: &[u8]) -> (String, Vec<u8>) {
    let text = String::from_utf8_lossy(stderr);
    let (mut report, mut rest) = (String::new(), String::new());
    for line in text.split_inclusive('\n') {
        if line.starts_with("vesper-hybrid: ") {
            report.push_str(line);
        } else {
            rest.push_str(line);
        }
    }
    (report, rest.into_bytes())
}

/// `assemble answered <n> package loads from Vesper (<m> assembled in
/// Rust)`: `(n, m)`.
fn answered(report: &str) -> (u64, u64) {
    let Some(tail) = report
        .lines()
        .find_map(|l| l.strip_prefix("vesper-hybrid: assemble answered "))
    else {
        return (0, 0);
    };
    let n = tail.split(' ').next().and_then(|n| n.parse().ok());
    let m = tail
        .split('(')
        .nth(1)
        .and_then(|t| t.split(' ').next())
        .and_then(|n| n.parse().ok());
    (n.unwrap_or(0), m.unwrap_or(0))
}

/// `load read <n> package graphs in Vesper (<m> handed back to Rust)`:
/// `(n, m)`.
fn read(report: &str) -> (u64, u64) {
    let Some(tail) = report
        .lines()
        .find_map(|l| l.strip_prefix("vesper-hybrid: load read "))
    else {
        return (0, 0);
    };
    let n = tail.split(' ').next().and_then(|n| n.parse().ok());
    let m = tail
        .split('(')
        .nth(1)
        .and_then(|t| t.split(' ').next())
        .and_then(|n| n.parse().ok());
    (n.unwrap_or(0), m.unwrap_or(0))
}

/// `cost assemble`'s `<n> differ` field, when the assembly ran.
fn differ(report: &str) -> Option<u64> {
    let line = report
        .lines()
        .find(|l| l.starts_with("vesper-hybrid: cost assemble: "))?;
    if line.contains(": 0 calls") {
        return None;
    }
    let before = line.split(" differ").next()?;
    before.rsplit(' ').next()?.parse().ok()
}

#[test]
fn package_load_matches_the_default_compiler() {
    let root = repository();
    let default = default_compiler();
    let hybrid = hybrid();
    let stride: usize = std::env::var("VESPER_DRIVER_PACKAGES_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .max(1);
    let packages: Vec<PathBuf> = corpus_packages(&root).into_iter().step_by(stride).collect();
    let mut mismatches = vec![];
    let mut cases: usize = 0;
    let (mut vesper, mut rust) = (0, 0);
    let (mut read_vesper, mut read_back) = (0, 0);
    let (mut d_time, mut h_time) = (Duration::ZERO, Duration::ZERO);
    for package in &packages {
        let shown = package.strip_prefix(&root).unwrap_or(package);
        let shown = shown.to_string_lossy().replace('\\', "/");
        let tests = has_tests(package);
        for args in [
            &["check"][..],
            &["check", "--json"][..],
            &["check", "--include-tests"][..],
        ] {
            let json = args.contains(&"--json");
            if json && !shown.starts_with("tests/fixtures/packages") {
                continue;
            }
            if args.contains(&"--include-tests") && !tests {
                continue;
            }
            let mut argv = args.to_vec();
            argv.push(&shown);
            cases += 1;
            let t = Instant::now();
            let d = run(&default, &root, &argv, None);
            d_time += t.elapsed();
            // `VESPER_HYBRID_STATS=time` also loads the package with the
            // Rust loader and compares (`cost assemble`'s `differ`); the
            // report lines are left out of the compared stderr.
            let t = Instant::now();
            let h = run(&hybrid, &root, &argv, Some("time"));
            h_time += t.elapsed();
            let (report, stderr) = split_report(&h.stderr);
            let mut diff = vec![];
            if d.status.code() != h.status.code() {
                diff.push("exit status");
            }
            if d.stdout != h.stdout {
                diff.push("stdout");
            }
            if d.stderr != stderr {
                diff.push("stderr");
            }
            if !diff.is_empty() {
                mismatches.push(format!(
                    "{}: {} (default {:?}, hybrid {:?})",
                    argv.join(" "),
                    diff.join(", "),
                    String::from_utf8_lossy(&d.stderr),
                    String::from_utf8_lossy(&stderr),
                ));
            }
            if json {
                continue;
            }
            let (assembled, fallback) = answered(&report);
            vesper += assembled;
            rust += fallback;
            let (r, back) = read(&report);
            read_vesper += r;
            read_back += back;
            match differ(&report) {
                Some(0) => {}
                Some(n) => mismatches.push(format!(
                    "{shown}: the Vesper assembly differs from packages::load_for_target ({n})"
                )),
                // A package the Rust loader assembled (sugar, manifest
                // errors) or a command that stopped before loading.
                None if assembled == 0 => {}
                None => mismatches.push(format!("{shown}: no assemble cost line in {report:?}")),
            }
        }
    }
    eprintln!(
        "driver package load: {} packages ({read_vesper} read in Vesper, {read_back} handed back; \
         {vesper} assembled in Vesper, {rust} in Rust); check default {:.2} s, hybrid {:.2} s \
         ({:.3}x); {} differ",
        packages.len(),
        d_time.as_secs_f64(),
        h_time.as_secs_f64(),
        h_time.as_secs_f64() / d_time.as_secs_f64().max(1e-9),
        mismatches.len()
    );
    println!(
        "flip-gate differential differences={} cases={cases}",
        mismatches.len()
    );
    assert!(
        vesper > 0,
        "no package was assembled in Vesper (stride {stride})"
    );
    assert!(
        read_vesper > 0,
        "no package graph was read in Vesper (stride {stride})"
    );
    assert!(
        mismatches.is_empty(),
        "the Vesper package load differs on {} runs:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

/// The prefix of a Windows verbatim path (`\\?\C:\...`).
const VERBATIM_PREFIX: &str = r"\\?\";

/// A package source with one function, so a dependency has a root module.
const LIB_SOURCE: &str = "pub fn one() -> i32 {\n    1\n}\n";

/// An absolute dependency path (`dir.join(path)` is the path itself): the
/// Vesper reader loads the graph (none handed back) and `vesper check` prints
/// what the default compiler prints, for a found dependency, a missing
/// `Loom.toml` and a version that does not match. On Windows the path also
/// comes with forward slashes and with a verbatim prefix (`winpath` of
/// packages/vesper-driver-front, #6541).
#[test]
fn absolute_dependency_paths_match_the_default_compiler() {
    let default = default_compiler();
    let hybrid = hybrid();
    let base =
        std::env::temp_dir().join(format!("vesper-absolute-dependency-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let dep = base.join("dep");
    std::fs::create_dir_all(dep.join("src")).unwrap();
    std::fs::write(
        dep.join("Loom.toml"),
        "[package]\nname = \"@abs/dep\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    std::fs::write(dep.join("src/lib.ves"), LIB_SOURCE).unwrap();
    let mut cases = vec![
        ("found", dep.display().to_string(), "0.1"),
        (
            "dotted",
            format!("{}/../dep/.", base.join("dep").display()),
            "0.1",
        ),
        ("missing", base.join("nowhere").display().to_string(), "0.1"),
        ("version", dep.display().to_string(), "9.0"),
        ("version_caret", dep.display().to_string(), "^9.0"),
    ];
    if cfg!(windows) {
        let slashes = dep.display().to_string().replace('\\', "/");
        cases.push(("slashes", slashes, "0.1"));
        cases.push((
            "verbatim",
            format!(r"{VERBATIM_PREFIX}{}", dep.display()),
            "0.1",
        ));
        cases.push((
            "verbatim_missing",
            format!(r"{VERBATIM_PREFIX}{}", base.join("nowhere").display()),
            "0.1",
        ));
    }
    let mut mismatches = vec![];
    for (name, path, version) in cases {
        let user = base.join(name);
        std::fs::create_dir_all(user.join("src")).unwrap();
        std::fs::write(
            user.join("Loom.toml"),
            format!(
                "[package]\nname = \"@abs/user\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n\
                 [dependencies]\n\"@abs/dep\" = {{ version = \"{version}\", path = '{path}' }}\n"
            ),
        )
        .unwrap();
        std::fs::write(user.join("src/lib.ves"), LIB_SOURCE).unwrap();
        let argv = ["check", name];
        let d = run(&default, &base, &argv, None);
        let h = run(&hybrid, &base, &argv, Some("time"));
        let (report, stderr) = split_report(&h.stderr);
        if d.status.code() != h.status.code() || d.stdout != h.stdout || d.stderr != stderr {
            mismatches.push(format!(
                "{name}: default {:?} {:?}, hybrid {:?} {:?}",
                d.status.code(),
                String::from_utf8_lossy(&d.stderr),
                h.status.code(),
                String::from_utf8_lossy(&stderr)
            ));
        }
        let (_, back) = read(&report);
        if !report.contains("vesper-hybrid: load read ") || back != 0 {
            mismatches.push(format!("{name}: the graph was handed back to Rust"));
        }
        if let Some(n) = differ(&report).filter(|n| *n != 0) {
            mismatches.push(format!("{name}: the Vesper assembly differs ({n})"));
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// A `.ves` file or a directory whose name is not UTF-8: the loader shows it
/// with `to_string_lossy`, and `vesper check` must print what the default
/// compiler prints with the graph read in Vesper (none handed back).
#[cfg(unix)]
#[test]
fn non_utf8_names_match_the_default_compiler() {
    use std::os::unix::ffi::OsStrExt;
    const INVALID_BYTE: u8 = 0xff;
    let default = default_compiler();
    let hybrid = hybrid();
    let base = std::env::temp_dir().join(format!("vesper-non-utf8-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut mismatches = vec![];
    for (name, bad_dir) in [("file", false), ("directory", true)] {
        let package = base.join(name);
        let src = package.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            package.join("Loom.toml"),
            "[package]\nname = \"@bad/names\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
        )
        .unwrap();
        std::fs::write(src.join("lib.ves"), LIB_SOURCE).unwrap();
        let mut bad = b"bad".to_vec();
        bad.push(INVALID_BYTE);
        let bad = std::ffi::OsStr::from_bytes(&bad).to_owned();
        if bad_dir {
            let dir = src.join(&bad);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("inner.ves"), LIB_SOURCE).unwrap();
        } else {
            let mut file = bad.clone();
            file.push(".ves");
            std::fs::write(src.join(file), LIB_SOURCE).unwrap();
        }
        let argv = ["check", name];
        let d = run(&default, &base, &argv, None);
        let h = run(&hybrid, &base, &argv, Some("time"));
        let (report, stderr) = split_report(&h.stderr);
        if d.status.code() != h.status.code() || d.stdout != h.stdout || d.stderr != stderr {
            mismatches.push(format!(
                "{name}: default {:?} {:?}, hybrid {:?} {:?}",
                d.status.code(),
                String::from_utf8_lossy(&d.stderr),
                h.status.code(),
                String::from_utf8_lossy(&stderr)
            ));
        }
        let (_, back) = read(&report);
        if !report.contains("vesper-hybrid: load read ") || back != 0 {
            mismatches.push(format!("{name}: the graph was handed back to Rust"));
        }
        if let Some(n) = differ(&report).filter(|n| *n != 0) {
            mismatches.push(format!("{name}: the Vesper assembly differs ({n})"));
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// The parser's source byte budget (`ParseLimits::default().max_source_bytes`).
const MAX_SOURCE_BYTES: usize = 1024 * 1024;

/// A module over the parse's source byte budget: `vesper check` prints what
/// the default compiler prints (the parse refuses the source with E0003 and the
/// diagnostic display profile's "rendering unavailable" line), with the graph
/// read in Vesper (none handed back).
#[test]
fn oversized_sources_match_the_default_compiler() {
    let default = default_compiler();
    let hybrid = hybrid();
    let base = std::env::temp_dir().join(format!("vesper-oversized-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut mismatches = vec![];
    for (name, extra) in [("over", 1), ("exact", 0)] {
        let package = base.join(name);
        let src = package.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            package.join("Loom.toml"),
            "[package]\nname = \"@big/source\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
        )
        .unwrap();
        // A comment line pads the source to the budget plus `extra` bytes.
        let mut text = String::from(LIB_SOURCE);
        let padding = (MAX_SOURCE_BYTES + extra).saturating_sub(text.len() + "//\n".len());
        text.push_str("//");
        text.push_str(&"x".repeat(padding));
        text.push('\n');
        assert_eq!(text.len(), MAX_SOURCE_BYTES + extra);
        std::fs::write(src.join("lib.ves"), text).unwrap();
        let argv = ["check", name];
        let d = run(&default, &base, &argv, None);
        let h = run(&hybrid, &base, &argv, Some("time"));
        let (report, stderr) = split_report(&h.stderr);
        if d.status.code() != h.status.code() || d.stdout != h.stdout || d.stderr != stderr {
            mismatches.push(format!(
                "{name}: default {:?} {:?}, hybrid {:?} {:?}",
                d.status.code(),
                String::from_utf8_lossy(&d.stderr),
                h.status.code(),
                String::from_utf8_lossy(&stderr)
            ));
        }
        let (_, back) = read(&report);
        if !report.contains("vesper-hybrid: load read ") || back != 0 {
            mismatches.push(format!("{name}: the graph was handed back to Rust"));
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// A `Loom.toml` the loader cannot decode or validate: `vesper check` prints the
/// manifest errors (`Loom.toml: <message>`, or `<subject>: <message>` per
/// validation diagnostic) the default compiler prints, for the root
/// package and for a dependency, with the graph read in Vesper (none handed
/// back).
#[test]
fn manifest_syntax_errors_match_the_default_compiler() {
    let default = default_compiler();
    let hybrid = hybrid();
    let base = std::env::temp_dir().join(format!("vesper-manifest-syntax-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let valid = "[package]\nname = \"@bad/dep\"\nversion = \"0.1.0\"\nedition = \"2026\"\n";
    let cases = [
        ("not_toml", "this is = = not toml\n"),
        ("unclosed_table", "[package\nname = \"@bad/dep\"\n"),
        ("missing_package", "[dependencies]\n"),
        ("wrong_type", "[package]\nname = 1\nversion = \"0.1.0\"\n"),
        (
            "unknown_field",
            "[package]\nname = \"@bad/dep\"\nversion = \"0.1.0\"\nbogus = true\n",
        ),
        (
            "network_sandbox",
            "[package]\nname = \"@bad/dep\"\nversion = \"0.1.0\"\n\n[build-sandbox]\nallow_network = true\n",
        ),
        (
            "invalid_feature_name",
            "[package]\nname = \"@bad/dep\"\nversion = \"0.1.0\"\n\n[features.\"Bad Name\"]\n",
        ),
        (
            "undeclared_feature_dependency",
            "[package]\nname = \"@bad/dep\"\nversion = \"0.1.0\"\n\n[features.f]\ndeps = [\"@nope/x\"]\n",
        ),
        (
            "bad_version",
            "[package]\nname = \"@bad/dep\"\nversion = \"not.a.version\"\n",
        ),
        (
            "bad_requirement",
            "[package]\nname = \"@bad/dep\"\nversion = \"0.1.0\"\n\n[dependencies]\n\"@bad/x\" = { version = \"~~1\" }\n",
        ),
        (
            "several_errors",
            "[package]\nname = \"@bad/dep\"\nversion = \"0.1.0\"\n\n[build-sandbox]\nallow_network = true\n\n[features.\"Bad Name\"]\ndeps = [\"@nope/x\"]\nfeatures = [\"missing\"]\n",
        ),
    ];
    let mut mismatches = vec![];
    for (name, bad) in cases {
        for dependency in [false, true] {
            let case = format!("{name}_{}", if dependency { "dep" } else { "root" });
            let package = base.join(&case);
            let dep = package.join("dep");
            std::fs::create_dir_all(package.join("src")).unwrap();
            std::fs::create_dir_all(dep.join("src")).unwrap();
            std::fs::write(dep.join("src/lib.ves"), LIB_SOURCE).unwrap();
            std::fs::write(package.join("src/lib.ves"), LIB_SOURCE).unwrap();
            if dependency {
                std::fs::write(dep.join("Loom.toml"), bad).unwrap();
                std::fs::write(
                    package.join("Loom.toml"),
                    "[package]\nname = \"@bad/user\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n\
                     [dependencies]\n\"@bad/dep\" = { version = \"0.1\", path = \"dep\" }\n",
                )
                .unwrap();
            } else {
                std::fs::write(dep.join("Loom.toml"), valid).unwrap();
                std::fs::write(package.join("Loom.toml"), bad).unwrap();
            }
            let argv = ["check", case.as_str()];
            let d = run(&default, &base, &argv, None);
            let h = run(&hybrid, &base, &argv, Some("time"));
            let (report, stderr) = split_report(&h.stderr);
            if d.status.code() != h.status.code() || d.stdout != h.stdout || d.stderr != stderr {
                mismatches.push(format!(
                    "{case}: default {:?} {:?}, hybrid {:?} {:?}",
                    d.status.code(),
                    String::from_utf8_lossy(&d.stderr),
                    h.status.code(),
                    String::from_utf8_lossy(&stderr)
                ));
            }
            let (_, back) = read(&report);
            if !report.contains("vesper-hybrid: load read ") || back != 0 {
                mismatches.push(format!("{case}: the graph was handed back to Rust"));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// The files of a package: relative path and text.
type Files = Vec<(&'static str, String)>;

/// A legacy `macro` in a module whose parse failed: `vesper check` prints only
/// the migration error over the macro's keyword (`ModuleSugar::discover`) and
/// expands none of the module's sugar, as the default compiler does, with the
/// graph read in Vesper (none handed back), for the root package, for a
/// dependency, beside imported sugar and beside another module's own syntax
/// error.
#[test]
fn legacy_macros_match_the_default_compiler() {
    const MACRO: &str =
        "macro keep($value: expr) -> expr {\n    quote {\n        $value\n    }\n}\n";
    const SUGAR: &str = "pub sugar twice: call {\n    rule (twice!($value:expr_syntax)) => {\n        wrapping_add($value, $value)\n    }\n}\n";
    let default = default_compiler();
    let hybrid = hybrid();
    let base = std::env::temp_dir().join(format!("vesper-legacy-macro-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let manifest = |name: &str, dependency: bool| {
        let mut text =
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n");
        if dependency {
            text.push_str(
                "\n[dependencies]\n\"@macro/dep\" = { version = \"0.1\", path = \"dep\" }\n",
            );
        }
        text
    };
    let main = format!("{MACRO}\nfn main() -> u64 {{\n    keep!(21)\n}}\n");
    let main_with_sugar = format!(
        "use self::helpers::{{twice}};\n\n{MACRO}\nfn main() -> u64 {{\n    keep!(twice!(21))\n}}\n"
    );
    let own_sugar = format!("{SUGAR}\n{MACRO}\nfn main() -> u64 {{\n    twice!(21)\n}}\n");
    // (name, root files, dependency files)
    let cases: [(&str, Files, Files); 5] = [
        ("plain", vec![("src/main.ves", main.clone())], vec![]),
        (
            "imported_sugar",
            vec![
                ("src/main.ves", main_with_sugar),
                ("src/helpers.ves", SUGAR.to_owned()),
            ],
            vec![],
        ),
        ("own_sugar", vec![("src/main.ves", own_sugar)], vec![]),
        (
            "other_module_error",
            vec![
                (
                    "src/main.ves",
                    format!(
                        "use self::helpers::{{one}};\n\n{MACRO}\nfn main() -> u64 {{\n    one()\n}}\n"
                    ),
                ),
                (
                    "src/helpers.ves",
                    "pub fn one( -> u64 {\n    1\n}\n".to_owned(),
                ),
            ],
            vec![],
        ),
        (
            "dependency",
            vec![("src/lib.ves", LIB_SOURCE.to_owned())],
            vec![(
                "src/lib.ves",
                format!("{MACRO}\npub fn one() -> u64 {{\n    1\n}}\n"),
            )],
        ),
    ];
    let mut mismatches = vec![];
    for (name, root, dependency) in cases {
        let package = base.join(name);
        let dep = package.join("dep");
        let has_dependency = !dependency.is_empty();
        std::fs::create_dir_all(package.join("src")).unwrap();
        std::fs::write(
            package.join("Loom.toml"),
            manifest("@macro/user", has_dependency),
        )
        .unwrap();
        for (path, text) in &root {
            std::fs::write(package.join(path), text).unwrap();
        }
        if has_dependency {
            std::fs::create_dir_all(dep.join("src")).unwrap();
            std::fs::write(dep.join("Loom.toml"), manifest("@macro/dep", false)).unwrap();
            for (path, text) in &dependency {
                std::fs::write(dep.join(path), text).unwrap();
            }
        }
        let argv = ["check", name];
        let d = run(&default, &base, &argv, None);
        let h = run(&hybrid, &base, &argv, Some("time"));
        let (report, stderr) = split_report(&h.stderr);
        if d.status.code() != h.status.code() || d.stdout != h.stdout || d.stderr != stderr {
            mismatches.push(format!(
                "{name}: default {:?} {:?}, hybrid {:?} {:?}",
                d.status.code(),
                String::from_utf8_lossy(&d.stderr),
                h.status.code(),
                String::from_utf8_lossy(&stderr)
            ));
        }
        let (_, back) = read(&report);
        if !report.contains("vesper-hybrid: load read ") || back != 0 {
            mismatches.push(format!("{name}: the graph was handed back to Rust"));
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// The versions a dependency has in `version_spellings_match_the_default_compiler`:
/// plain, with a pre-release and build metadata, and one the requirements
/// below mostly match.
const DEPENDENCY_VERSIONS: &[&str] = &["0.1.0", "0.1.0-beta.2+build.9", "2.5.7"];

/// The spellings `semver::VersionReq` reads: an operator or none, a partial
/// version, wildcards, a pre-release, build metadata, several comparators and
/// spaces. A dependency that does not match them shows each as `Display`
/// writes it (`2` is `^2`, `2.x` is `2.*`, the build metadata drops).
const REQUIREMENTS: &[&str] = &[
    "^2",
    "2",
    "2.*",
    "2.x",
    "~1.2",
    "~1.2.3",
    "=1.0.0",
    "=1.0.0-alpha.1+build.5",
    ">1.5",
    ">=1.5, <2",
    "  >= 1.5.0 ,  < 2.0.0-rc.1  ",
    " ^1.2.3 ",
    "<=3.4",
    "<3",
    "*",
    "^0.0.3",
    "^0.2",
    "1.2.3",
    "0.1.0-beta.2",
    "0.*",
];

/// A dependency whose requirement does not match its version (or does): the
/// error shows both as `semver` displays them, whatever their spelling, and
/// the Vesper reader loads the graph (none handed back, #6541).
#[test]
fn version_spellings_match_the_default_compiler() {
    let default = default_compiler();
    let hybrid = hybrid();
    let base =
        std::env::temp_dir().join(format!("vesper-version-spellings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut mismatches = vec![];
    for (v, version) in DEPENDENCY_VERSIONS.iter().enumerate() {
        let dep = base.join(format!("dep{v}"));
        std::fs::create_dir_all(dep.join("src")).unwrap();
        std::fs::write(
            dep.join("Loom.toml"),
            format!(
                "[package]\nname = \"@odd/dep\"\nversion = \"{version}\"\nedition = \"2026\"\n"
            ),
        )
        .unwrap();
        std::fs::write(dep.join("src/lib.ves"), LIB_SOURCE).unwrap();
        for (r, requirement) in REQUIREMENTS.iter().enumerate() {
            let name = format!("user{v}_{r}");
            let user = base.join(&name);
            std::fs::create_dir_all(user.join("src")).unwrap();
            std::fs::write(
                user.join("Loom.toml"),
                format!(
                    "[package]\nname = \"@odd/user\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n\
                     [dependencies]\n\"@odd/dep\" = {{ version = '{requirement}', path = '../dep{v}' }}\n"
                ),
            )
            .unwrap();
            std::fs::write(user.join("src/lib.ves"), LIB_SOURCE).unwrap();
            let argv = ["check", name.as_str()];
            let d = run(&default, &base, &argv, None);
            let h = run(&hybrid, &base, &argv, Some("time"));
            let (report, stderr) = split_report(&h.stderr);
            if d.status.code() != h.status.code() || d.stdout != h.stdout || d.stderr != stderr {
                mismatches.push(format!(
                    "{version} against {requirement:?}: default {:?} {:?}, hybrid {:?} {:?}",
                    d.status.code(),
                    String::from_utf8_lossy(&d.stderr),
                    h.status.code(),
                    String::from_utf8_lossy(&stderr)
                ));
            }
            let (_, back) = read(&report);
            if !report.contains("vesper-hybrid: load read ") || back != 0 {
                mismatches.push(format!(
                    "{version} against {requirement:?}: the graph was handed back to Rust"
                ));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// The directory the relative inputs below are read from, and the package
/// (a manifest error, so its `Loom.toml` is shown) and the source with a
/// parse error (its `.ves` is shown) they name.
const RELATIVE_INPUT_DIRECTORY: &str = "tests/fixtures/packages";
const RELATIVE_INPUT_PACKAGES: &[&str] = &["reject/version_mismatch", "reject/parse_error"];

/// A package given by a relative path with `.`, `..` and repeated slashes:
/// the loader shows its `Loom.toml` as `Path::components` reads the input
/// (`./a/../b` stays), the sources it finds normalized.
#[test]
fn relative_inputs_match_the_default_compiler() {
    let default = default_compiler();
    let hybrid = hybrid();
    let cwd = repository().join(RELATIVE_INPUT_DIRECTORY);
    let mut mismatches = vec![];
    for package in RELATIVE_INPUT_PACKAGES {
        let leaf = package.rsplit('/').next().unwrap();
        for input in [
            package.to_string(),
            format!("./{package}"),
            format!("{package}/"),
            format!("reject/./{leaf}"),
            format!("reject//{leaf}"),
            format!("reject/../{package}"),
            format!("../packages/{package}"),
            format!("./../packages/./{package}/."),
        ] {
            let argv = ["check", input.as_str()];
            let d = run(&default, &cwd, &argv, None);
            let h = run(&hybrid, &cwd, &argv, Some("time"));
            let (report, stderr) = split_report(&h.stderr);
            if d.status.code() != h.status.code() || d.stdout != h.stdout || d.stderr != stderr {
                mismatches.push(format!(
                    "{input}: default {:?} {:?}, hybrid {:?} {:?}",
                    d.status.code(),
                    String::from_utf8_lossy(&d.stderr),
                    h.status.code(),
                    String::from_utf8_lossy(&stderr)
                ));
            }
            let (_, back) = read(&report);
            if !report.contains("vesper-hybrid: load read ") || back != 0 {
                mismatches.push(format!("{input}: the graph was handed back to Rust"));
            }
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
