//! `bool`, C strings, OS error codes, non-NULL handle results and enums
//! through `.vsys` packages (self-hosting SH1 lane 7, #1150), moved off the
//! Rust `vsys_packages` test (#6851, part of #6801).
//!
//! * `tests/ffi/vsys_values` is an executable over `c/values.c` that exits 0
//!   when every result is right: `bool` crosses as one byte; `nocapture in s:
//!   CStr` passes a terminated copy of a `Slice[u8]` and refuses one holding
//!   a NUL without calling C; `-> ForeignVal[T] errno` pairs the result with
//!   the error code; `ForeignVal[NonNull[H]]` has no error arm; enums cross
//!   as their discriminants.
//! * A package names its `.vsys` files in its manifest (`[package] vsys`),
//!   and a dependency carries its own imports to the executables that use
//!   it; the manifest's paths are checked.
//!
//! Not moved: the JIT and evaluator-host agreement (dropped), and the
//! `isolated(mpk)` grant the evaluator host must not turn into a direct call
//! (`Handler::IsolatedMpk` is a Rust `Imports` option).
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::Temp;
use std::path::PathBuf;

/// The package under test, in `tests/ffi`.
const PACKAGE: &str = "vsys_values";

/// The library name in `sys/probe.vsys` (`link = "static"`).
const LIBRARY: &str = "vesper_values";

/// The exit status of an executable whose checks all passed.
const ALL_MATCH: i32 = 0;

/// What the app of the graph below exits with when its dependency's import
/// works: `flip(false)` is true.
const FLIPPED: i32 = 7;

/// The file the refusal cases write in a copy of the package.
const LIB: &str = "src/lib.ves";

fn package() -> PathBuf {
    ffi::package(PACKAGE)
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#6912: the Stage 2 native body hook declines this package"]
fn values_cross_to_c() {
    if !ffi::have_c_tools() {
        return;
    }
    let t = Temp::new("values");
    let package = package();
    ffi::static_archive(&t.0, &[&package.join("c/values.c")], LIBRARY);
    let status = ffi::build_and_run(&package, &t.0.join("values.bin"), &t.0);
    assert_eq!(status, Some(ALL_MATCH), "the number of the failed check");
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn a_cstr_with_sink_and_a_matched_non_null_result_are_refused() {
    // A refused C string would skip a finalizer.
    let vsys = "sys library Probe (target = \"@TARGET@\", abi = \"@ABI@\", link = \"static\", name = \"p\", \
        artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {
        linear extern type H;
        fn probe_close(sink h: H, nocapture in why: CStr) -> ForeignVal[Unit];
    }\n";
    let outcome = ffi::check_copy(
        &package(),
        &[("sys/probe.vsys", vsys), (LIB, "fn f() -> u64 { 0 }")],
    );
    assert!(!outcome.ok, "accepted");
    assert!(outcome.text.contains("sink"), "{}", outcome.text);
    // Matching a non-NULL handle result as a `Result` is a type error.
    let outcome = ffi::check_copy(
        &package(),
        &[(
            LIB,
            "pub fn main() -> u64 eff [Ffi[Probe]] {
                match Probe::probe_make(41) {
                    Result::Ok(c) => Probe::probe_get(in c),
                    Result::Err(_) => 0,
                }
            }",
        )],
    );
    assert!(!outcome.ok, "accepted");
}

/// The graph's `Probe` library: `flip` calls it.
const FLIP: &str = "pub fn flip(b: bool) -> bool eff [Ffi[Probe]] {
    match Probe::probe_not(b) {
        Result::Ok(v) => v,
        Result::Err(_) => b,
    }
}
";

/// `@t/app` (root, an executable) over `@t/flip`, which carries `Probe` when
/// `vsys_field` names it. Returns the app's directory.
fn flip_graph(t: &Temp, vsys_field: &str) -> PathBuf {
    t.write(
        "flip/Loom.toml",
        &format!(
            "[package]\nname = \"@t/flip\"\nversion = \"0.1.0\"\nedition = \"2026\"\ncapability_ceiling = [\"Ffi[Probe]\"]\n{vsys_field}\n"
        ),
    );
    t.write(
        "flip/sys/probe.vsys",
        &std::fs::read_to_string(package().join("sys/probe.vsys")).unwrap(),
    );
    t.write("flip/src/lib.ves", FLIP);
    t.write(
        "app/Loom.toml",
        "[package]\nname = \"@t/app\"\nversion = \"0.1.0\"\nedition = \"2026\"\ncapability_ceiling = [\"Ffi[Probe]\"]\n\n[dependencies]\n\"@t/flip\" = { version = \"^0.1\", path = \"../flip\" }\n",
    );
    t.write(
        "app/src/main.ves",
        "use @t/flip::flip;\n\npub fn main() -> u64 eff [Ffi[Probe]] {\n    if flip(false) { 7 } else { 9 }\n}\n",
    );
    t.0.join("app")
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#6912: the Stage 2 native body hook declines this package"]
fn a_dependency_carries_its_vsys_import() {
    if !ffi::have_c_tools() {
        return;
    }
    let t = Temp::new("dep");
    ffi::static_archive(&t.0, &[&package().join("c/values.c")], LIBRARY);
    let app = flip_graph(&t, "vsys = [\"sys/probe.vsys\"]");
    let status = ffi::build_and_run(&app, &t.0.join("app.bin"), &t.0);
    assert_eq!(status, Some(FLIPPED));
    // Without the manifest field the dependency's calls do not check.
    let t = Temp::new("nodep");
    let app = flip_graph(&t, "");
    let out = support::vesper().arg("check").arg(&app).output().unwrap();
    assert!(!out.status.success(), "{}", ffi::text(&out));
}

#[test]
fn manifest_vsys_paths_are_checked() {
    for (field, why) in [
        ("vsys = [\"sys/missing.vsys\"]", "no such file"),
        ("vsys = [\"../flip/sys/probe.vsys\"]", "no `..`"),
        ("vsys = [\"/etc/probe.vsys\"]", "relative path"),
        ("vsys = [\"sys/probe.txt\"]", "expected a .vsys file"),
        (
            "vsys = [\"sys/probe.vsys\", \"./sys/probe.vsys\"]",
            "named twice",
        ),
    ] {
        let t = Temp::new("bad");
        let app = flip_graph(&t, field);
        let out = support::vesper().arg("check").arg(&app).output().unwrap();
        assert!(!out.status.success(), "{field}: accepted");
        let text = ffi::text(&out);
        assert!(text.contains(why), "{field}: {text}");
    }
}
