//! `vesper build --lib` (export ABI `vesper.native.export-abi/1`): the
//! pilot's committed binding is current, refusals are typed, and objects
//! build for every hosted target with their C symbols.
//!
//! The library is built by the compiler the ports are built with,
//! [`vesper_port_harness::COMPILER_ENV`], as a process (#2836): this crate
//! no longer links the Rust compiler. Bazel passes it. Under Cargo the
//! test falls back to the workspace's `target/debug/vesper` and otherwise
//! says so and passes. SH7 qualification requires the CLI produced by the
//! executable differential and keeps the independent compiler as an oracle.
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_port_harness::stage2::backend::Backend;

#[path = "stage2_executable/foreign_object.rs"]
mod foreign_object;

const SH7_COMPILER_ENV: &str = "VESPER_SH7_COMPILER";
/// The export ABI the interface file names.
const EXPORT_ABI: &str = "vesper.native.export-abi/1";
/// The pilot's library name (and symbol prefix).
const PILOT: &str = "pilot";
/// The Rust module path the pilot's committed binding takes its types from.
const PILOT_TYPES: &str = "crate";

fn pilot() -> PathBuf {
    let here = std::fs::canonicalize(env!("CARGO_MANIFEST_DIR")).expect("crate directory");
    here.parent().expect("crates/").join("vesper-port-pilot")
}

fn bazel() -> bool {
    std::env::var_os("TEST_SRCDIR").is_some()
}

/// The compiler: [`vesper_port_harness::COMPILER_ENV`], else the
/// workspace's debug build when it exists.
fn compiler() -> Option<PathBuf> {
    if Backend::from_environment().unwrap() == Backend::Sh7 {
        return Some(qualified_compilers().0.clone());
    }
    if let Some(path) = std::env::var_os(vesper_port_harness::COMPILER_ENV) {
        let path = PathBuf::from(path);
        return Some(std::fs::canonicalize(&path).unwrap_or(path));
    }
    assert!(
        !bazel(),
        "{} must be set under Bazel",
        vesper_port_harness::COMPILER_ENV
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(|dir| root.join(dir))
        .unwrap_or_else(|| root.join("target"));
    let exe = target
        .join("debug")
        .join(format!("vesper{}", std::env::consts::EXE_SUFFIX));
    if exe.is_file() {
        return Some(exe);
    }
    eprintln!(
        "skipped: set {} or build the compiler (`cargo build --bin vesper`)",
        vesper_port_harness::COMPILER_ENV
    );
    None
}

fn qualified_compilers() -> &'static (PathBuf, PathBuf) {
    static PAIR: std::sync::OnceLock<(PathBuf, PathBuf)> = std::sync::OnceLock::new();
    PAIR.get_or_init(|| {
        let required = |name: &str| {
            let path = std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| panic!("SH7 qualification requires {name}"));
            std::fs::canonicalize(path).unwrap_or_else(|e| panic!("{name}: {e}"))
        };
        let candidate = required(SH7_COMPILER_ENV);
        let reference = required(vesper_port_harness::COMPILER_ENV);
        let digest = |path: &Path| {
            let mut hasher = blake3::Hasher::new();
            hasher
                .update_reader(std::fs::File::open(path).unwrap())
                .unwrap();
            hasher.finalize()
        };
        assert_ne!(
            digest(&candidate),
            digest(&reference),
            "SH7 needs an independent reference compiler"
        );
        (candidate, reference)
    })
}

/// What one `vesper build --lib` produced.
struct Library {
    object: Vec<u8>,
    interface: Value,
    binding: String,
}

/// A fresh scratch directory for one build.
fn scratch() -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "vesper-port-export-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

/// Build `source` as library `library`, or the compiler's error output.
fn build(
    compiler: &Path,
    library: &str,
    source: &str,
    target: Option<&str>,
    types: Option<&str>,
) -> Result<Library, String> {
    let dir = scratch();
    let input = dir.join("lib.ves");
    std::fs::write(&input, source).expect("write the source");
    let (object, interface, binding) = (
        dir.join("lib.o"),
        dir.join("lib.json"),
        dir.join("binding.rs"),
    );
    let mut command = Command::new(compiler);
    command.args(["build", "--lib", "--lib-name", library]);
    if let Some(target) = target {
        command.args(["--target", target]);
    }
    command
        .arg(&input)
        .arg("-o")
        .arg(&object)
        .arg("--interface")
        .arg(&interface)
        .arg("--rust-binding")
        .arg(&binding);
    if let Some(types) = types {
        command.args(["--rust-types", types]);
    }
    let out = command
        .output()
        .unwrap_or_else(|e| panic!("{}: {e}", compiler.display()));
    let result = if out.status.success() {
        let read = |p: &Path| std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        Ok(Library {
            object: read(&object),
            interface: serde_json::from_slice(&read(&interface)).expect("interface JSON"),
            binding: String::from_utf8(read(&binding)).expect("UTF-8 binding"),
        })
    } else {
        assert_eq!(out.status.code(), Some(1), "compiler failed: {out:?}");
        Err(format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ))
    };
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn pilot_source() -> String {
    std::fs::read_to_string(pilot().join("vesper/pilot.ves")).expect("pilot source")
}

fn pilot_library(compiler: &Path, target: Option<&str>) -> Library {
    build(compiler, PILOT, &pilot_source(), target, Some(PILOT_TYPES))
        .unwrap_or_else(|e| panic!("pilot: {e}"))
}

#[test]
fn pilot_binding_is_current() {
    let Some(compiler) = compiler() else { return };
    let library = pilot_library(&compiler, None);
    vesper_port_harness::check_binding(&pilot().join("port/binding.rs"), &library.binding)
        .expect("regenerate with VESPER_PORT_BLESS=1 cargo test -p vesper-port-pilot --features vesper-port");
}

fn function<'a>(interface: &'a Value, name: &str) -> &'a Value {
    interface["functions"]
        .as_array()
        .expect("functions")
        .iter()
        .find(|f| f["name"] == name)
        .unwrap_or_else(|| panic!("no function {name}"))
}

fn names(interface: &Value) -> Vec<&str> {
    interface["functions"]
        .as_array()
        .expect("functions")
        .iter()
        .map(|f| f["name"].as_str().expect("name"))
        .collect()
}

#[test]
fn pilot_interface_lists_every_pub_fn() {
    let Some(compiler) = compiler() else { return };
    let i = pilot_library(&compiler, None).interface;
    assert_eq!(i["abi"], EXPORT_ABI);
    // `collatz_from` is private: it is compiled (collatz_steps calls it)
    // but not exported.
    assert_eq!(
        names(&i),
        [
            "add_i8",
            "area",
            "bounds",
            "clamp",
            "collatz_steps",
            "first_some",
            "gcd",
            "is_digit",
            "midpoint",
            "ratio",
            "sum_u16"
        ]
    );
    let ratio = function(&i, "ratio");
    assert_eq!(ratio["symbol"], "vesper_pilot_ratio");
    assert_eq!(ratio["fail_record_words"], 2);
    let named = |name: &str| serde_json::json!({"kind": "named", "name": name, "args": []});
    assert_eq!(
        ratio["errors"],
        Value::Array(vec![named("ArithOverflow"), named("RuntimeError")])
    );
    let midpoint = function(&i, "midpoint");
    assert_eq!(midpoint["result_pointer"], true);
    assert!(
        midpoint["params"]
            .as_array()
            .expect("params")
            .iter()
            .all(|p| p["pointer"] == true)
    );
    assert_eq!(i["types"]["Shape"]["words"], 3);
    assert_eq!(i["types"]["Point"]["words"], 2);
}

#[test]
fn objects_build_for_every_hosted_target() {
    let Some(compiler) = compiler() else { return };
    for (target, symbol) in [
        ("x86_64-unknown-linux-gnu", "vesper_pilot_gcd"),
        ("aarch64-unknown-linux-gnu", "vesper_pilot_gcd"),
        ("aarch64-apple-darwin", "_vesper_pilot_gcd"),
        ("x86_64-apple-darwin", "_vesper_pilot_gcd"),
        ("x86_64-pc-windows-msvc", "vesper_pilot_gcd"),
    ] {
        let a = pilot_library(&compiler, Some(target));
        let b = pilot_library(&compiler, Some(target));
        assert_eq!(a.object, b.object, "{target}: objects are deterministic");
        let reference = if Backend::from_environment().unwrap() == Backend::Sh7 {
            pilot_library(&qualified_compilers().1, Some(target))
        } else {
            b
        };
        assert_eq!(
            a.interface, reference.interface,
            "{target}: ABI metadata differs"
        );
        assert_eq!(
            a.binding, reference.binding,
            "{target}: Rust binding differs"
        );
        foreign_object::compare(target, &a.object, &reference.object).unwrap();
        let found = a
            .object
            .windows(symbol.len())
            .any(|w| w == symbol.as_bytes());
        assert!(found, "{target}: {symbol} missing from the object");
    }
}

fn refusal(compiler: &Path, source: &str) -> String {
    match build(compiler, "t", source, None, None) {
        Ok(_) => panic!("exported:\n{source}"),
        Err(message) => message,
    }
}

#[test]
fn unexportable_functions_are_refused_with_the_reason() {
    let Some(compiler) = compiler() else { return };
    let cases = [
        (
            "pub fn id[T](sink x: T) -> T { x }",
            "cannot export generic function 'id'",
        ),
        (
            "effect Tick { fn tick() -> i64; }\npub fn f() -> i64 eff [Tick] { Tick::tick() }",
            "effect Tick is not exportable",
        ),
        // Export ABI v2 (#898) exports `inout` scalars and handle types, and
        // by-value sequences and strings (#932); what it still refuses is
        // listed in tests/native_export_v2.rs.
        (
            "struct S { xs: ChunkSeq[u64] }\npub fn f(sink s: S) -> u64 { 0 }",
            "a handle that owns a sequence, taken by value",
        ),
        (
            "copy struct Pair[T] { a: T, b: T }\npub fn p(x: Pair[i64]) -> i64 { x.a }",
            "is a generic user type",
        ),
        (
            "fn private() -> i64 { 1 }",
            "library has no `pub fn` to export",
        ),
    ];
    for (source, expected) in cases {
        let message = refusal(&compiler, source);
        assert!(
            message.contains(expected),
            "{source}\nexpected '{expected}', got: {message}"
        );
    }
}

#[test]
fn every_refusal_is_reported_together() {
    let Some(compiler) = compiler() else { return };
    let message = refusal(
        &compiler,
        "pub fn a[T](sink x: T) -> T { x }\npub fn b[U](sink x: U) -> U { x }",
    );
    assert!(
        message.contains("'a'") && message.contains("'b'"),
        "{message}"
    );
}

#[test]
fn library_names_prefix_symbols() {
    let Some(compiler) = compiler() else { return };
    let bad = build(
        &compiler,
        "Bad-Name",
        "pub fn one() -> i64 { 1 }",
        None,
        None,
    )
    .err()
    .expect("a bad library name is refused");
    assert!(bad.contains("must match [a-z][a-z0-9_]*"), "{bad}");
}

#[test]
fn binding_declares_types_without_a_types_path() {
    let Some(compiler) = compiler() else { return };
    let text = build(&compiler, PILOT, &pilot_source(), None, None)
        .unwrap_or_else(|e| panic!("pilot: {e}"))
        .binding;
    assert!(
        text.contains("pub struct Point { pub x: i64, pub y: i64 }"),
        "{text}"
    );
    assert!(text.contains("pub enum Shape {"));
    assert!(text.contains("pub enum RatioError {"));
    assert!(text.contains("fn vesper_pilot_ratio(a: i64, b: i64, fail: *mut u64) -> i64;"));
}

#[test]
fn visibility_is_read_from_tokens() {
    let Some(compiler) = compiler() else { return };
    // Comments between `pub` and `fn`, and `@fip pub fn`, still export.
    let source = "pub/* API */fn one() -> i64 {\n    1\n}\n\n@fip\npub fn two() -> i64 {\n    2\n}\n\nfn hidden() -> i64 {\n    3\n}\n";
    let i = build(&compiler, "t", source, None, None)
        .unwrap_or_else(|e| panic!("exports: {e}"))
        .interface;
    assert_eq!(names(&i), ["one", "two"]);
}

#[test]
fn fip_exports_distinguish_plain_results_from_caller_slots() {
    let Some(compiler) = compiler() else { return };
    let plain = "@fip\npub fn square(x: u64) -> u64 { wrapping_mul(x, x) }";
    let slot = "@fip\npub fn allocate(x: i64) -> Box[i64] eff [] { Box::new_in_caller(x) }";
    let forwarded = "@fip\nfn allocate(x: i64) -> Box[i64] eff [] { Box::new_in_caller(x) }
        @fip\npub fn forward(x: i64) -> Box[i64] eff [] { allocate(x) }";
    let library = build(&compiler, PILOT, plain, None, None)
        .unwrap_or_else(|e| panic!("slot-free export: {e}"));
    assert_eq!(names(&library.interface), ["square"]);
    for source in [slot, forwarded] {
        let reason = refusal(&compiler, source);
        assert!(reason.contains("vesper:"), "{reason}");
    }
    if Backend::from_environment().unwrap() == Backend::Sh7 {
        let reference = &qualified_compilers().1;
        let expected = build(reference, PILOT, plain, None, None)
            .unwrap_or_else(|e| panic!("slot-free reference: {e}"));
        assert_eq!(library.interface, expected.interface);
        assert_eq!(library.binding, expected.binding);
        for source in [slot, forwarded] {
            let reason = refusal(reference, source);
            assert!(reason.contains("caller Box slot"), "{reason}");
        }
    }
}
