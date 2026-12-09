//! Opaque Bridge handles for `.vsys` imports (§16.3, port wave P3b lane 3,
//! #1065), moved off the Rust `ffi_lowering` library (#6849, #6851, part of
//! #6801): `linear`/`affine extern type` handles that imports create, lend
//! `in`/`inout` and consume `sink`, and byte slices lent to C in place.
//!
//! The worked example is a stateful AEAD sealer. `tests/ffi/handles` holds
//! its Vesper entries (from `tests/fixtures/ffi_handles/aead.ves`) as Vesper
//! tests that run on the evaluator against the C library in `c/aead.c`,
//! built here as a shared library; each checks the value and that every
//! sealer was finalized once, including on the `Fail` exit of a tampered
//! packet. The misuse fixtures, `.vsys` declaration checks, library builds
//! and refusals are checked here on copies of the package.
//!
//! Not moved: the JIT's refusal of unbound symbols and the object-level
//! link count (`CompiledObject::link`, `verify_artifact`), which are Rust
//! APIs, the ABI classification of a handle parameter (`vesper_ffi::sys`
//! internals), and the timing measurement (`measure_seal_through_handle`).
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::Temp;
use std::{fs, path::PathBuf};

/// The package under test, in `tests/ffi`.
const PACKAGE: &str = "handles";

/// The Vesper tests in the package's `src/lib.ves`.
const PACKAGE_TESTS: usize = 6;

/// The library name in `sys/aead.vsys` (`link = "dynamic"`).
const LIBRARY: &str = "vesper_aead";

/// Fuel for the 20,000 seals of the stateful and stateless loops.
const SEAL_FUEL: &str = "2000000000";

/// The file the misuse cases replace in a copy of the package.
const LIB: &str = "src/lib.ves";

/// What a `.vsys` file of one library looks like around `body`.
fn library(name: &str, link: &str, body: &str) -> String {
    format!(
        "sys library {name} (target = \"@TARGET@\", abi = \"@ABI@\", link = \"static\", name = \"{link}\", \
         artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {{ {body} }}\n"
    )
}

fn package() -> PathBuf {
    ffi::package(PACKAGE)
}

fn misuse_fixture(name: &str) -> String {
    let path = support::repo_root()
        .join("tests/fixtures/ffi_handles/misuse")
        .join(format!("{name}.ves"));
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#1996: `vesper test` is not available in the Rust-free vesper yet"]
fn a_stateful_aead_runs_through_linear_handles() {
    let t = Temp::new("run");
    ffi::shared_library(&t.0, &package().join("c/aead.c"), LIBRARY);
    let (ok, text) = ffi::package_tests(&package(), &t.0, &["--fuel", SEAL_FUEL]);
    assert!(ok, "{text}");
    assert!(
        text.contains(&format!("tests: {PACKAGE_TESTS} passed, 0 failed")),
        "{text}"
    );
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn handle_misuse_is_a_typed_diagnostic() {
    // Checker diagnostics: (fixture, code).
    for (name, code) in [
        ("leak", "E0302"),
        ("leak_on_branch", "E0309"),
        ("double_finalize", "E0303"),
        ("use_after_finalize", "E0303"),
        ("copy", "E0303"),
        ("compare_linear", "E0302"),
        ("compare_affine", "E0200"),
        ("compare_option_affine", "E0200"),
        ("compare_wrapped_affine", "E0200"),
        ("live_across_fail", "E0402"),
    ] {
        let outcome = ffi::check_copy(&package(), &[(LIB, &misuse_fixture(name))]);
        assert!(!outcome.ok, "{name}: accepted");
        assert!(
            outcome.has_code(code),
            "{name}: want {code}, got {}",
            outcome.text
        );
    }
    // Front-end diagnostics.
    for name in ["construct", "destructure", "construct_positional"] {
        let outcome = ffi::check_copy(&package(), &[(LIB, &misuse_fixture(name))]);
        assert!(!outcome.ok, "{name}: accepted");
        assert!(
            outcome.text.contains("HandleMisuse"),
            "{name}: {}",
            outcome.text
        );
    }
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn vsys_handle_declarations_are_validated() {
    const UNUSED: &str = "fn g() -> u64 { 0 }";
    let check = |body: &str| {
        ffi::check_copy(
            &package(),
            &[("sys/aead.vsys", &library("L", "l", body)), (LIB, UNUSED)],
        )
    };
    let refused = |body: &str, needle: &str| {
        let outcome = check(body);
        assert!(!outcome.ok, "accepted: {body}");
        assert!(outcome.text.contains(needle), "{body}: {}", outcome.text);
    };
    // A linear type needs a finalizer.
    refused(
        "linear extern type H; fn h_new() -> ForeignVal[Option[H]];",
        "no finalizer",
    );
    // Handle parameters need a mode; `out` and `nocapture` are not modes.
    refused(
        "affine extern type H; fn f(h: H) -> ForeignVal[Unit];",
        "needs a mode",
    );
    refused(
        "affine extern type H; fn f(out h: H) -> ForeignVal[Unit];",
        "nocapture",
    );
    refused(
        "affine extern type H; fn f(nocapture in h: H) -> ForeignVal[Unit];",
        "H",
    );
    // Capturing pointers stay rejected.
    refused("fn f(in p: u32) -> ForeignVal[Unit];", "nocapture");
    refused("fn f(in p: CSlice[u8]) -> ForeignVal[Unit];", "nocapture");
    // `sink` needs an extern type; Option results need a handle.
    refused("fn f(sink x: u64) -> ForeignVal[Unit];", "extern type");
    refused("fn f() -> ForeignVal[Option[u64]];", "extern type");
    // Names are unique across enums, wire structs and extern types.
    refused(
        "affine extern type H; enum H: u8 { A = 1 } fn f() -> ForeignVal[Unit];",
        "collides",
    );
    refused(
        "affine extern type H; affine extern type H; fn f() -> ForeignVal[Unit];",
        "duplicate",
    );
    // A valid library.
    let outcome = check(
        "linear extern type H; affine extern type V;
         fn h_new(seed: u64) -> ForeignVal[Option[H]];
         fn h_use(inout h: H, in v: V, nocapture inout b: CSlice[u8]) -> ForeignVal[u32];
         fn h_free(sink h: H) -> ForeignVal[Unit];",
    );
    assert!(outcome.ok, "{}", outcome.text);
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn handle_types_belong_to_one_library() {
    // Two libraries naming the same opaque type would let one library's
    // handle reach the other's imports, so the import set is refused.
    let lib = |name: &str| {
        let l = name.to_lowercase();
        library(
            name,
            &l,
            &format!(
                "affine extern type H; fn {l}_h() -> ForeignVal[Option[H]]; fn {l}_use(in h: H) -> ForeignVal[u64];"
            ),
        )
    };
    let manifest = fs::read_to_string(package().join("Loom.toml"))
        .unwrap()
        .replace("sys/aead.vsys", "sys/a.vsys\", \"sys/b.vsys");
    let outcome = ffi::check_copy(
        &package(),
        &[
            ("Loom.toml", &manifest),
            ("sys/a.vsys", &lib("A")),
            ("sys/b.vsys", &lib("B")),
            (LIB, "fn f() -> u64 { 0 }"),
        ],
    );
    assert!(!outcome.ok, "accepted");
    assert!(outcome.text.contains("'H'"), "{}", outcome.text);
}

#[test]
fn source_slices_only_for_packed_elements() {
    let vsys = library(
        "W",
        "w",
        "fn w_sum(nocapture in s: CSlice[u16]) -> ForeignVal[u64]; fn w_len(nocapture in s: CSlice[u8]) -> ForeignVal[u64];",
    );
    let check =
        |source: &str| ffi::check_copy(&package(), &[("sys/aead.vsys", &vsys), (LIB, source)]);
    let ok = check("fn f(in s: Slice[u8]) -> u64 eff [Ffi[W]] { W::w_len(in s) }");
    assert!(ok.ok, "{}", ok.text);
    // u16 elements are 8-byte words in native slices, not C's 2 bytes.
    let bad = check("fn f(in s: Slice[u16]) -> u64 eff [Ffi[W]] { W::w_sum(in s) }");
    assert!(!bad.ok, "accepted");
}

/// A library built as `vesper build --lib` builds it (the port path:
/// `// @export vsys <Lib> rust=<shim>`). Handles stay inside Vesper.
fn export(body: &str) -> Result<String, String> {
    let t = Temp::new("export");
    let package = package();
    t.write(
        "Loom.toml",
        &fs::read_to_string(package.join("Loom.toml")).unwrap(),
    );
    t.write(
        "sys/aead.vsys",
        &fs::read_to_string(package.join("sys/aead.vsys")).unwrap(),
    );
    t.write(
        LIB,
        &format!("// @export vsys Aead rust=crate::shim\n{body}"),
    );
    let binding = t.0.join("binding.rs");
    let out = support::vesper()
        .args(["build", "--lib", "--lib-name", "t"])
        .arg(&t.0)
        .arg("-o")
        .arg(t.0.join("t.o"))
        .arg("--rust-binding")
        .arg(&binding)
        .output()
        .unwrap();
    if out.status.success() {
        Ok(fs::read_to_string(&binding).unwrap())
    } else {
        Err(ffi::text(&out))
    }
}

#[test]
fn export_libraries_keep_handles_inside() {
    // Internal handles and in-place slices compile into a port library.
    let binding = export(
        "pub fn seal_packet(key: u64, inout p: Slice[u8]) -> u32 eff [Ffi[Aead]] {
            match Aead::aead_sealer_new(key) {
                Some(s) => {
                    let mut s = s;
                    let code = Aead::aead_seal(inout s, inout p);
                    Aead::aead_sealer_free(sink s);
                    code
                },
                None => 1,
            }
        }\n",
    )
    .unwrap();
    assert!(binding.contains("seal_packet"), "{binding}");
    assert!(!binding.contains("$handle"), "{binding}");
    // A handle in an exported signature is a typed refusal.
    for body in [
        "pub fn take(inout s: Sealer) -> u32 eff [Ffi[Aead]] { 0 }\n",
        "pub fn make() -> Option[Sealer] eff [Ffi[Aead]] { Aead::aead_sealer_new(1) }\n",
    ] {
        let e = export(body).unwrap_err();
        assert!(e.contains("opaque .vsys extern-type handle"), "{e}");
    }
}

#[test]
#[ignore = "#2918: build --verify and --codegen of .vsys packages are not in the Rust-free vesper"]
fn verified_backend_and_wasm_refuse_foreign_handles() {
    let t = Temp::new("backends");
    let package = package();
    t.write(
        "Loom.toml",
        &fs::read_to_string(package.join("Loom.toml")).unwrap(),
    );
    t.write(
        "sys/aead.vsys",
        &fs::read_to_string(package.join("sys/aead.vsys")).unwrap(),
    );
    let lib = fs::read_to_string(package.join(LIB)).unwrap();
    let program = lib.split("\ntest {").next().unwrap();
    t.write(
        "src/main.ves",
        &format!("{program}\npub fn main() -> u64 eff [Ffi[Aead]] {{\n    paths()\n}}\n"),
    );
    let run = |args: &[&str]| {
        let out = support::vesper()
            .arg("build")
            .arg(&t.0)
            .args(args)
            .arg("-o")
            .arg(t.0.join("out.bin"))
            .output()
            .unwrap();
        assert!(!out.status.success(), "{args:?}: accepted");
        ffi::text(&out)
    };
    // The verified backend has no foreign calls.
    let text = run(&["--codegen", "verified"]);
    assert!(text.contains(".vsys imports"), "{text}");
    // WebAssembly has no foreign calls.
    let text = run(&["--target", "wasm32-wasip2"]);
    assert!(text.contains("Ffi$Aead"), "{text}");
}
