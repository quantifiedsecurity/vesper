//! `build --lib` of a package in the Vesper driver (hd_step `LibBuild`,
//! #1893): the driver module runs the Stage 2 port builder's pipeline
//! (@vesper/export-build, its native-lib request, @vesper/native-lib) and
//! leaves a build it declines to the Rust `LibBuild` pass
//! (packages/vesper-driver-passes/src/lib_build.ves).
//!
//! Every library a port crate links whose source is a package
//! (tests/self_host_codegen_export/ports.rs) is built by the default
//! compiler and by `vesper-hybrid`, as the port harness builds it (an
//! explicit triple, the interface and the Rust binding). The object, the
//! interface, the binding and stdout must be byte-identical, whichever
//! side built them. At `VESPER_HYBRID_STATS` the driver says whether it
//! built each library in Vesper; at least [`MIN_VESPER_BUILT`] must be.
//! Raise it as more objects come out of @vesper/native-lib.
//!
//! The hybrid runs with `VESPER_HYBRID_RUST_PRODUCER=1`: its Vesper AST
//! optimizer meets equal-cost extraction ties that egg breaks the other
//! way (tests/codegen_export.rs `OPTIMIZE_EQUAL_COST_TIES`), so a build
//! left to `LibBuild` would differ for that reason alone. The Vesper path
//! does not use that optimizer.
//!
//! `DRIVER_LIB_BUILD_PORTS=aura,warp` limits the corpus, and
//! `VESPER_DRIVER_LIB_BUILD_STRIDE=n` builds every nth package (Bazel);
//! either skips the floor. The default compiler is found as tests/driver.rs
//! finds it.
#[allow(dead_code)]
#[path = "../../../tests/self_host_codegen_export/ports.rs"]
mod ports;

use ports::{PORTS, Port, Source, port_input};
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "support/reference_encoders.rs"]
mod reference_encoders;

/// Libraries the driver must build in Vesper.
const MIN_VESPER_BUILT: usize = 2;
/// The target every library is built for, as the port harness's Stage 2
/// differential builds it (an explicit triple with no extra CPU features,
/// so objects do not depend on the machine).
const TRIPLE: &str = "x86_64-unknown-linux-gnu";
/// The hybrid's switch to the Rust AST optimizer's extraction.
const RUST_PRODUCER: (&str, &str) = ("VESPER_HYBRID_RUST_PRODUCER", "1");
/// The driver's stats line for a library it built (`lib_build_stats`).
const BUILT_IN_VESPER: &str = " in Vesper";
const STATS_PREFIX: &str = "vesper-hybrid: lib build ";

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

fn absolute(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        which(&path).unwrap_or(path)
    }
}

fn hybrid() -> PathBuf {
    absolute(PathBuf::from(env!("CARGO_BIN_EXE_vesper-hybrid")))
}

fn default_compiler() -> PathBuf {
    for var in ["VESPER_DEFAULT_COMPILER", "VESPER_PORT_COMPILER"] {
        if let Some(path) = std::env::var_os(var) {
            let path = absolute(PathBuf::from(path));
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

fn selected(library: &str) -> bool {
    match std::env::var("DRIVER_LIB_BUILD_PORTS") {
        Ok(list) if !list.is_empty() => list.split(',').any(|l| l.trim() == library),
        _ => true,
    }
}

/// One build's outputs, stdout, and the hybrid's stats lines.
struct Built {
    object: Vec<u8>,
    interface: Vec<u8>,
    binding: Vec<u8>,
    stdout: String,
    stats: String,
}

fn build(compiler: &Path, port: &Port, input: &Path, out: &Path, env: &[(&str, &str)]) -> Built {
    let (_, library, _, rust_types, _) = *port;
    std::fs::create_dir_all(out).expect("create the output directory");
    let object = out.join(format!("{library}.o"));
    let interface = out.join(format!("{library}.json"));
    let binding = out.join(format!("{library}_binding.rs"));
    let mut c = Command::new(compiler);
    reference_encoders::select(&mut c);
    c.args(["build", "--lib", "--lib-name", library, "--target", TRIPLE])
        .arg(input)
        .arg("-o")
        .arg(&object)
        .arg("--interface")
        .arg(&interface)
        .arg("--rust-binding")
        .arg(&binding)
        .env("VESPER_HYBRID_STATS", "1")
        .envs(env.iter().copied());
    if let Some(types) = rust_types {
        c.args(["--rust-types", types]);
    }
    let o = c
        .output()
        .unwrap_or_else(|e| panic!("{}: {e}", compiler.display()));
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(
        o.status.success(),
        "{library} ({}): {stderr}",
        compiler.display()
    );
    let read = |p: &Path| std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    // The output path differs between the two builds; the summary names it.
    let stdout = String::from_utf8_lossy(&o.stdout).replace(&*object.to_string_lossy(), "<out>");
    Built {
        object: read(&object),
        interface: read(&interface),
        binding: read(&binding),
        stdout,
        stats: stderr
            .lines()
            .filter(|l| l.starts_with(STATS_PREFIX))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

#[test]
fn package_lib_builds_match_the_default_compiler() {
    let repo = repository();
    let hybrid = hybrid();
    let default = default_compiler();
    let scratch = std::env::temp_dir().join(format!("vesper-driver-lib-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let mut differ = vec![];
    let mut in_vesper = vec![];
    let mut left = vec![];
    let stride: usize = std::env::var("VESPER_DRIVER_LIB_BUILD_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(1);
    let mut packages = 0usize;
    for port in PORTS.iter().filter(|p| selected(p.1)) {
        let library = port.1;
        // Only a package directory takes the Vesper path.
        if !matches!(port.2, Source::Path(_)) {
            continue;
        }
        let input = port_input(port, &repo, &scratch).expect("the port's input");
        if !input.join("Loom.toml").is_file() {
            continue;
        }
        packages += 1;
        if !(packages - 1).is_multiple_of(stride) {
            continue;
        }
        let rust = build(
            &default,
            port,
            &input,
            &scratch.join("rust").join(library),
            &[],
        );
        let ours = build(
            &hybrid,
            port,
            &input,
            &scratch.join("hybrid").join(library),
            &[RUST_PRODUCER],
        );
        for (what, a, b) in [
            ("object", &rust.object, &ours.object),
            ("interface", &rust.interface, &ours.interface),
            ("binding", &rust.binding, &ours.binding),
            (
                "stdout",
                &rust.stdout.as_bytes().to_vec(),
                &ours.stdout.as_bytes().to_vec(),
            ),
        ] {
            if a != b {
                differ.push(format!("{library} {what}"));
            }
        }
        if ours.stats.ends_with(BUILT_IN_VESPER) {
            in_vesper.push(library);
        } else {
            left.push(format!("{library}: {}", ours.stats));
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!(
        "driver lib build: {} built in Vesper, {} left to Rust, {} differ",
        in_vesper.len(),
        left.len(),
        differ.len()
    );
    eprintln!("  in Vesper: {in_vesper:?}");
    for l in &left {
        eprintln!("  {l}");
    }
    assert!(differ.is_empty(), "outputs differ: {differ:?}");
    assert!(
        in_vesper.len() >= MIN_VESPER_BUILT
            || stride > 1
            || std::env::var_os("DRIVER_LIB_BUILD_PORTS").is_some(),
        "only {} of at least {MIN_VESPER_BUILT} libraries were built in Vesper",
        in_vesper.len()
    );
}
