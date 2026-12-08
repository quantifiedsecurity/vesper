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

use handlers::{names_handler, opens_handler};
use ports::{PORTS, Port, Source, port_input};
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "support/handlers.rs"]
mod handlers;
#[path = "support/reference_encoders.rs"]
mod reference_encoders;

/// Libraries the driver must build in Vesper.
const MIN_VESPER_BUILT: usize = 2;
/// Probe builds under an option the driver must make in Vesper (the
/// stateful-handler `--no-opt` ones are left to Rust).
const MIN_OPTION_BUILDS: usize = 30;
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

/// The target and flags a port library is built with.
struct PortOptions {
    target: Option<&'static str>,
    flags: &'static [&'static str],
}

/// As the port harness builds it: an explicit triple, no flags.
const PORT_BASELINE: PortOptions = PortOptions {
    target: Some(TRIPLE),
    flags: &[],
};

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

fn build(
    compiler: &Path,
    port: &Port,
    input: &Path,
    out: &Path,
    env: &[(&str, &str)],
    option_set: &PortOptions,
) -> Built {
    let (_, library, _, rust_types, _) = *port;
    std::fs::create_dir_all(out).expect("create the output directory");
    let object = out.join(format!("{library}.o"));
    let interface = out.join(format!("{library}.json"));
    let binding = out.join(format!("{library}_binding.rs"));
    let mut c = Command::new(compiler);
    reference_encoders::select(&mut c);
    c.args(["build", "--lib", "--lib-name", library]);
    if let Some(target) = option_set.target {
        c.args(["--target", target]);
    }
    c.args(option_set.flags)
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
            &PORT_BASELINE,
        );
        let ours = build(
            &hybrid,
            port,
            &input,
            &scratch.join("hybrid").join(library),
            &[RUST_PRODUCER],
            &PORT_BASELINE,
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

/// One probe package: a library of one root module.
struct Probe {
    name: &'static str,
    source: &'static str,
}

/// Sources whose objects depend on the options below: a generic function
/// for `--instance`, `floor` and `trunc` (SSE4.1 rounds), a loop, a
/// private call, and a stateful handler (unoptimized, Vesper lowers it flat
/// and its object is not Rust's, #6391).
const PROBES: &[Probe] = &[
    Probe {
        name: "scalar",
        source: "pub fn one() -> i64 { 1 }\n",
    },
    Probe {
        name: "generic",
        source: "pub fn id[T](sink x: T) -> T { x }\npub fn one() -> i64 { 1 }\n",
    },
    Probe {
        name: "directive",
        source: "// @export instance id[u8]\npub fn id[T](sink x: T) -> T { x }\n",
    },
    Probe {
        name: "float",
        source: "pub fn f(x: f64) -> f64 { floor(x) + sqrt(x) }\npub fn g(x: f64) -> f64 { trunc(x) }\n",
    },
    Probe {
        name: "loops",
        source: "pub fn sum(n: i64) -> i64 {\n    let mut t = 0;\n    for i in 0..n {\n        if i == 7 {\n            return t;\n        }\n        t = wrapping_add(t, i);\n    }\n    t\n}\n",
    },
    Probe {
        name: "private_call",
        source: "fn one() -> i64 {\n    1\n}\n\nfn add_one(n: i64) -> i64 {\n    wrapping_add(n, one())\n}\n\npub fn twice(n: i64) -> i64 {\n    wrapping_add(add_one(n), add_one(one()))\n}\n",
    },
    Probe {
        name: "handler",
        source: "pub linear effect Counter {\n    fn next() -> i64;\n}\n\nfn tick(n: i64) -> i64 eff [c: Counter] {\n    wrapping_add(c.next(), n)\n}\n\npub fn count_once() -> i64 {\n    handle c: Counter state k = 0 in {\n        tick(5)\n    } with {\n        return (value, k) => wrapping_add(value, k),\n        next(k, resume) => resume(k, wrapping_add(k, 1)),\n    }\n}\n",
    },
];

/// The flag that builds unoptimized.
const NO_OPT_FLAG: &str = "--no-opt";

/// A set of `build --lib` options: the target (none is the host's), the
/// flags, and the probes it applies to (all when empty).
struct Variant {
    name: &'static str,
    target: Option<&'static str>,
    flags: &'static [&'static str],
    only: &'static [&'static str],
}

const AARCH64: &str = "aarch64-unknown-linux-gnu";
/// Every x86-64 feature Cranelift has a setting for that `--target-features`
/// names (and `bogus`, which changes nothing).
const X86_FEATURES: &str = "avx2,fma,popcnt,lzcnt,bmi1,bmi2,sse4.2,sse4.1,ssse3,bogus";

const VARIANTS: &[Variant] = &[
    Variant {
        name: "baseline",
        target: Some(TRIPLE),
        flags: &[],
        only: &[],
    },
    Variant {
        name: "host",
        target: None,
        flags: &[],
        only: &[],
    },
    Variant {
        name: "no-opt",
        target: Some(TRIPLE),
        flags: &["--no-opt"],
        only: &[],
    },
    Variant {
        name: "no-opt host",
        target: None,
        flags: &["--no-opt"],
        only: &["scalar", "float", "loops", "private_call"],
    },
    Variant {
        name: "sse4.1",
        target: Some(TRIPLE),
        flags: &["--target-features", "sse4.1"],
        only: &["float", "scalar"],
    },
    Variant {
        name: "x86 features",
        target: Some(TRIPLE),
        flags: &["--target-features", X86_FEATURES],
        only: &["float", "loops", "private_call"],
    },
    Variant {
        name: "no-opt sse4.1",
        target: Some(TRIPLE),
        flags: &["--no-opt", "--target-features", "sse4.1"],
        only: &["float"],
    },
    Variant {
        name: "aarch64 features",
        target: Some(AARCH64),
        flags: &["--target-features", "lse,paca,fp16,avx2"],
        only: &["float", "loops", "scalar"],
    },
    Variant {
        name: "instance",
        target: Some(TRIPLE),
        flags: &["--instance", "id[u64]"],
        only: &["generic", "directive"],
    },
    Variant {
        name: "instances",
        target: Some(TRIPLE),
        flags: &["--instance", "wide=id[i64]", "--instance", "id[u8]"],
        only: &["generic"],
    },
    Variant {
        name: "instance host no-opt",
        target: None,
        flags: &["--no-opt", "--instance", "id[u64]"],
        only: &["generic"],
    },
];

/// `build --lib` of the package at `input` under `variant`.
fn build_probe(
    compiler: &Path,
    input: &Path,
    out: &Path,
    variant: &Variant,
    env: &[(&str, &str)],
) -> Built {
    std::fs::create_dir_all(out).expect("create the output directory");
    let object = out.join("probe.o");
    let interface = out.join("probe.json");
    let mut c = Command::new(compiler);
    reference_encoders::select(&mut c);
    c.args(["build", "--lib", "--lib-name", "probe"]);
    if let Some(target) = variant.target {
        c.args(["--target", target]);
    }
    c.args(variant.flags)
        .arg(input)
        .arg("-o")
        .arg(&object)
        .arg("--interface")
        .arg(&interface)
        .env("VESPER_HYBRID_STATS", "1")
        .envs(env.iter().copied());
    let o = c
        .output()
        .unwrap_or_else(|e| panic!("{}: {e}", compiler.display()));
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    let read = |p: &Path| std::fs::read(p).unwrap_or_default();
    Built {
        // A failed build writes nothing: both sides must fail alike.
        object: read(&object),
        interface: read(&interface),
        binding: o.status.code().unwrap_or(-1).to_string().into_bytes(),
        stdout: String::from_utf8_lossy(&o.stdout).replace(&*object.to_string_lossy(), "<out>"),
        stats: stderr
            .lines()
            .filter(|l| l.starts_with(STATS_PREFIX))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// Probe packages built under each option set by the default compiler and
/// by `vesper-hybrid` must be byte-identical (the exit status, stdout, the
/// object and the interface), whichever side built them. The driver builds
/// the host's target, `--target-features`, `--no-opt` and `--instance`
/// builds in Vesper too (`lib_build_vesper`); the object of an unoptimized
/// handler is not compared (Vesper lowers it flat, #6391).
#[test]
fn package_lib_option_builds_match_the_default_compiler() {
    let hybrid = hybrid();
    let default = default_compiler();
    let scratch =
        std::env::temp_dir().join(format!("vesper-driver-lib-opts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let mut differ = vec![];
    let mut in_vesper = vec![];
    let mut left = vec![];
    for probe in PROBES {
        let input = scratch.join("src").join(probe.name);
        std::fs::create_dir_all(input.join("src")).expect("create the probe package");
        std::fs::write(
            input.join("Loom.toml"),
            format!(
                "[package]\nname = \"@probe/{}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
                probe.name
            ),
        )
        .expect("write the manifest");
        std::fs::write(input.join("src/lib.ves"), probe.source).expect("write the source");
        for variant in VARIANTS {
            if !variant.only.is_empty() && !variant.only.contains(&probe.name) {
                continue;
            }
            let id = format!("{} / {}", probe.name, variant.name);
            let slug = format!("{}-{}", probe.name, variant.name.replace([' ', '.'], "_"));
            let rust = build_probe(
                &default,
                &input,
                &scratch.join("rust").join(&slug),
                variant,
                &[],
            );
            let ours = build_probe(
                &hybrid,
                &input,
                &scratch.join("hybrid").join(&slug),
                variant,
                &[RUST_PRODUCER],
            );
            let flat =
                variant.flags.contains(&NO_OPT_FLAG) && probe.source.lines().any(opens_handler);
            if flat {
                assert!(
                    ours.stats.ends_with(BUILT_IN_VESPER) && !ours.object.is_empty(),
                    "{id}: an unoptimized handler is built in Vesper: {}",
                    ours.stats
                );
            }
            for (what, a, b) in [
                ("object", &rust.object, &ours.object),
                ("interface", &rust.interface, &ours.interface),
                ("status", &rust.binding, &ours.binding),
                (
                    "stdout",
                    &rust.stdout.as_bytes().to_vec(),
                    &ours.stdout.as_bytes().to_vec(),
                ),
            ] {
                if a != b && !(flat && what == "object") {
                    differ.push(format!("{id} {what}"));
                }
            }
            if ours.stats.ends_with(BUILT_IN_VESPER) {
                in_vesper.push(id);
            } else {
                left.push(format!("{id}: {}", ours.stats));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!(
        "driver lib build options: {} built in Vesper, {} left to Rust, {} differ",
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
        in_vesper.len() >= MIN_OPTION_BUILDS,
        "only {} of at least {MIN_OPTION_BUILDS} option builds were made in Vesper",
        in_vesper.len()
    );
}

/// How many of the port packages `package_lib_option_builds_match_on_ports`
/// builds: every [`PORT_OPTIONS_STRIDE`]th (`VESPER_DRIVER_LIB_OPTIONS_STRIDE`
/// overrides it), since each is built four times.
const PORT_OPTIONS_STRIDE: usize = 6;
/// The option sets the port packages are built with besides the baseline:
/// `--no-opt`, and the host's target (the CPU Cranelift detects).
const PORT_OPTION_SETS: &[(&str, PortOptions)] = &[
    (
        "no-opt",
        PortOptions {
            target: Some(TRIPLE),
            flags: &["--no-opt"],
        },
    ),
    (
        "host",
        PortOptions {
            target: None,
            flags: &[],
        },
    ),
];

/// The port libraries built with `--no-opt` and for the host must match the
/// default compiler's, whichever side built them (the object of a library
/// with a handler is not compared under `--no-opt`: Vesper lowers it flat,
/// #6391).
#[test]
fn package_lib_option_builds_match_on_ports() {
    let repo = repository();
    let hybrid = hybrid();
    let default = default_compiler();
    let scratch =
        std::env::temp_dir().join(format!("vesper-driver-lib-ports-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let stride: usize = std::env::var("VESPER_DRIVER_LIB_OPTIONS_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(PORT_OPTIONS_STRIDE);
    let mut differ = vec![];
    let mut in_vesper = 0usize;
    let mut left = vec![];
    let mut packages = 0usize;
    for port in PORTS.iter().filter(|p| selected(p.1)) {
        let library = port.1;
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
        for (name, options) in PORT_OPTION_SETS {
            let rust = build(
                &default,
                port,
                &input,
                &scratch.join("rust").join(name).join(library),
                &[],
                options,
            );
            let ours = build(
                &hybrid,
                port,
                &input,
                &scratch.join("hybrid").join(name).join(library),
                &[RUST_PRODUCER],
                options,
            );
            let flat = options.flags.contains(&NO_OPT_FLAG) && names_handler(&input.join("src"));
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
                if a != b && !(flat && what == "object") {
                    differ.push(format!("{library} ({name}) {what}"));
                }
            }
            if ours.stats.ends_with(BUILT_IN_VESPER) {
                in_vesper += 1;
            } else {
                left.push(format!("{library} ({name}): {}", ours.stats));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!(
        "driver lib build options on ports: {in_vesper} built in Vesper, {} left to Rust, {} differ",
        left.len(),
        differ.len()
    );
    for l in &left {
        eprintln!("  {l}");
    }
    assert!(differ.is_empty(), "outputs differ: {differ:?}");
}
