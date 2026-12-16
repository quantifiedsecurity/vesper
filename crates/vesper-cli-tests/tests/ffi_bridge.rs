//! Bridge in the compiler (§13, wave-eight lane 20): `.vsys` imports and
//! `Ffi[Lib]` capabilities with native foreign calls, moved off the Rust
//! `ffi_lowering` test (#6851, part of #6801).
//!
//! `tests/ffi/bridge` is the worked example: an executable whose Vesper code
//! calls the C library `c/bridge.c` for scalars, validated enums and bools,
//! slices, wire structs and records, options and recursion, and a
//! `parallel_for` body that calls it. The Rust test linked the object with
//! a C host; here `main` runs the same eight scenarios and the library prints
//! each result. The refusals are `check` on copies of the package.
//!
//! Not moved, because they need Rust APIs or options the CLI does not have:
//! the per-call-site slice arities and the World's effect operations
//! (`CheckedForeign::calls`, `world`), the object's manifest, CLIF, link
//! and isolation symbols, target mismatches on `object(entry, target)`, the
//! `isolated(mpk)` handler tier (`Handler::IsolatedMpk` is a Rust `Imports`
//! option, not `.vsys` text) with its protection-key fault test and its
//! `parallel_for` refusal (`E0823`), and `pkru_revoke_mask`.
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::Temp;
use std::path::PathBuf;

/// The package under test, in `tests/ffi`.
const PACKAGE: &str = "bridge";

/// The library name in `sys/bridge.vsys` (`link = "static"`).
const LIBRARY: &str = "vesper_bridge";

/// The file the refusal cases write in a copy of the package.
const LIB: &str = "src/lib.ves";

/// What `main` prints: each scenario's reports and its result line, then the
/// ticks after the `parallel_for` body (four ticks and one more).
const EXPECTED_OUTPUT: &str = "\
1=42
2=-17
3=65535
4=-5
scenario 1 -> 12
10=10
11=202
12=2
13=30
14=200
15=9000
16=5
17=1000
18=1
19=6
20=1
21=6
22=9
23=110
scenario 2 -> 9444
20=91
21=88
22=89
23=6496457
24=1948128169
scenario 3 -> 3
30=5
31=18
32=1
33=16910071
34=16909061
35=6
36=254
37=3
38=2000
scenario 4 -> 16911326
40=13
41=30
42=-12
43=3
44=42
scenario 5 -> 0
50=3
51=999
52=41
53=4294967295
54=42
55=2
scenario 6 -> 0
60=3
60=2
60=1
scenario 7 -> 0
scenario 8 -> 3
70=8
";

/// What a `.vsys` file of the library `Narrow` looks like.
const NARROW: &str = r#"sys library Narrow (target = "@TARGET@", abi = "@ABI@", link = "static", name = "n", artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000") {
    fn takes_i32(x: i32) -> ForeignVal[i32];
    fn gives_ptr() -> ForeignVal[Ptr[u32]];
    fn fine() -> ForeignVal[u64];
}
"#;

fn package() -> PathBuf {
    ffi::package(PACKAGE)
}

/// `check` on the package with `source` as its library.
fn check(source: &str) -> ffi::Outcome {
    ffi::check_copy(&package(), &[(LIB, source)])
}

#[test]
fn bridge_slice_probe_preserves_conformances() {
    const BYTES: &str = r#"sys library Bridge (
    target = "@TARGET@", abi = "@ABI@",
    link = "dynamic", name = "c",
    artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000"
) {
    fn write(fd: i32, nocapture in data: CSlice[u8]) -> ForeignVal[i64];
}"#;
    const SEND: &str =
        "fn send(in bytes: Slice[u8]) -> i64 eff [Ffi[Bridge]] { Bridge::write(1, in bytes) }";
    let check_source =
        |source: &str| ffi::check_copy(&package(), &[("sys/bridge.vsys", BYTES), (LIB, source)]);
    for implementation in [
        "impl Eq for Key {}",
        "trait Read { fn read(in self) -> u64; } impl Read for Key { fn read(in self) -> u64 { self.id } }",
    ] {
        let source = format!("struct Key {{ id: u64 }}\n{implementation}\n{SEND}");
        let valid = check_source(&source);
        assert!(valid.ok, "{source}\n{}", valid.text);
        let bad_argument = check_source(&source.replace("Slice[u8]", "Slice[u32]"));
        assert!(!bad_argument.ok, "accepted the wrong slice element type");
        let bad_result = check_source(&source.replace("-> i64", "-> bool"));
        assert!(!bad_result.ok, "accepted the wrong foreign result type");
    }
}

#[test]
fn bridge_retained_callback_checks_helpers_and_signature() {
    const WORKERS: &str = r#"sys library Bridge (
    target = "@TARGET@", abi = "@ABI@",
    link = "dynamic", name = "c",
    artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000"
) {
    callback Worker(ctx: u64) -> ForeignVal[u64];
    fn start(retain entry: Worker) -> ForeignVal[i32];
    fn visit(nocapture entry: Worker) -> ForeignVal[i32];
    fn read_word(nocapture inout value: u64, addr: u64) -> ForeignVal[u64];
}"#;
    const REGISTER: &str = "pub fn register() -> i32 eff [Ffi[Bridge]] { Bridge::start(worker) }";
    const SCALAR: &str = r#"
fn read(ctx: u64) -> u64 eff [Ffi[Bridge]] {
    let mut value: u64 = 0;
    let _ = Bridge::read_word(inout value, ctx);
    value
}
fn worker(ctx: u64) -> u64 eff [Ffi[Bridge]] { read(ctx) }
"#;
    const AFFINE: &str = "fn helper(ctx: u64) -> u64 { let b = Box::new(ctx); ctx } fn worker(ctx: u64) -> u64 { helper(ctx) }";
    let check_worker = |functions: &str, register: &str| {
        let source = format!("{functions}\n{register}");
        ffi::check_copy(&package(), &[("sys/bridge.vsys", WORKERS), (LIB, &source)])
    };
    let accepted = check_worker(SCALAR, REGISTER);
    assert!(accepted.ok, "{}", accepted.text);
    let borrowed = check_worker(AFFINE, &REGISTER.replace("::start", "::visit"));
    assert!(borrowed.ok, "{}", borrowed.text);
    for functions in [
        AFFINE,
        "fn worker(ctx: u64) -> u64 { let b = Box::new(ctx); ctx }",
        "fn worker(ctx: u64) -> u64 eff [Fail[u64]] { ctx }",
        "fn worker(ctx: u64, other: u64) -> u64 { ctx }",
        "fn worker(ctx: u64) -> i64 { 1 }",
        "fn worker[T](ctx: u64) -> u64 { ctx }",
        "fn worker(ctx: u64) -> u64 { false }",
    ] {
        let rejected = check_worker(functions, REGISTER);
        assert!(!rejected.ok, "accepted {functions}");
    }
    let shadow = REGISTER.replace("Bridge::start", "let worker = |ctx| ctx; Bridge::start");
    assert!(
        !check_worker(SCALAR, &shadow).ok,
        "accepted a local callback"
    );
}

/// `source` is refused and the diagnostic contains `needle`.
fn refused(source: &str, needle: &str) {
    let outcome = check(source);
    assert!(!outcome.ok, "accepted:\n{source}");
    assert!(outcome.text.contains(needle), "{source}\n{}", outcome.text);
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "#6912: the Stage 2 native body hook declines this package"]
fn c_library_runs_under_vesper_scenarios() {
    if !ffi::have_c_tools() {
        return;
    }
    let t = Temp::new("bridge");
    let package = package();
    ffi::static_archive(&t.0, &[&package.join("c/bridge.c")], LIBRARY);
    let exe = t.0.join("bridge.bin");
    ffi::tool(
        support::vesper()
            .arg("build")
            .arg(&package)
            .arg("-o")
            .arg(&exe)
            .arg("--link-search")
            .arg(&t.0),
    );
    let out = std::process::Command::new(&exe).output().unwrap();
    assert!(out.status.success(), "{}", ffi::text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED_OUTPUT);
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn foreign_calls_require_the_library_capability() {
    const MISSING: &str = "Ffi[Bridge]";
    refused("fn f() -> u32 { Bridge::bridge_sum(1, 2) }", MISSING);
    // A pure caller of a foreign-capability function is rejected too.
    refused(
        "fn f() -> u32 eff [Ffi[Bridge]] { Bridge::bridge_sum(1, 2) } fn g() -> u32 { f() }",
        MISSING,
    );
    let outcome = check("fn f() -> u32 eff [Ffi[Bridge]] { Bridge::bridge_sum(1, 2) }");
    assert!(outcome.ok, "{}", outcome.text);
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn imports_are_resolved_with_typed_errors() {
    // (source, the front end's name for the refusal).
    for (source, kind) in [
        ("fn f() -> u32 eff [Ffi[Zlib]] { 1 }", "UnknownLibrary"),
        (
            "fn f() -> u32 eff [Ffi[Bridge]] { Bridge::nope(1) }",
            "UnknownForeignFunction",
        ),
        (
            "fn f() -> u64 eff [Ffi[Bridge]] { let g = Bridge::bridge_tick; 1 }",
            "ForeignValue",
        ),
        (
            "fn f() -> u64 eff [Realtime, Ffi[Bridge]] { Bridge::bridge_tick() }",
            "Realtime",
        ),
        (
            "fn f() -> u64 eff [Ffi[Bridge, Bridge]] { 1 }",
            "MalformedCapability",
        ),
        (
            "fn f() -> u64 { handle Ffi[Bridge] in { 1 } with { return x => x } }",
            "ForeignHandler",
        ),
        (
            "copy struct Pair { a: u64 } fn f() -> u64 { 1 }",
            "NameCollision",
        ),
        (
            "fn f() -> u64 eff [Ffi[Bridge]] { let x: u64 = 3; Bridge::bridge_opt_len(in x) }",
            "SliceArgument",
        ),
        (
            "fn f() -> u64 eff [Ffi[Bridge]] { let x: (u8, u8) = (1, 2); let y: u64 = 4; Bridge::bridge_copy(in x, inout y) }",
            "SliceArgument",
        ),
    ] {
        refused(source, &format!("{kind}: "));
    }
    // A slice argument must have the slice's element type.
    let outcome = check(
        "fn f() -> u64 eff [Ffi[Bridge]] { let x: (u32, u32) = (1, 2); let y: (u8, u8) = (0, 0); Bridge::bridge_copy(in x, inout y) }",
    );
    assert!(!outcome.ok && outcome.has_code("E0200"), "{}", outcome.text);
}

/// The refined result of `bridge_nonzero` in `sys/bridge.vsys`.
const NONZERO: &str = "{ v: u64 | v != 0 }";

/// The refined result of `bridge_level` in `sys/bridge.vsys`.
const LEVEL: &str = "{ v: i32 | v >= -5 && v <= 5 }";

/// `check` on a copy of the package whose `sys/bridge.vsys` has `from` replaced by `to`.
fn check_refined(from: &str, to: &str, source: &str) -> ffi::Outcome {
    let vsys = std::fs::read_to_string(package().join("sys/bridge.vsys")).unwrap();
    assert!(vsys.contains(from), "{from} is not in bridge.vsys");
    ffi::check_copy(
        &package(),
        &[("sys/bridge.vsys", &vsys.replace(from, to)), (LIB, source)],
    )
}

#[test]
fn refined_scalar_results_check_as_the_scalar_in_a_result() {
    const UNSIGNED: &str = "fn f(raw: u64) -> u64 eff [Ffi[Bridge]] { \
        match Bridge::bridge_nonzero(raw) { Ok(n) => n, Err(e) => e.raw } }";
    const SIGNED: &str = "fn f(raw: i32) -> i32 eff [Ffi[Bridge]] { \
        match Bridge::bridge_level(raw) { Ok(v) => v, Err(_) => 0 } }";
    for range in [
        NONZERO,
        "{ v: u64 | v >= 1 }",
        "{ v: u64 | v > 0 }",
        "{ v: u64 | v != 0 && v <= 4096 }",
        "{ v: u64 | v != 1 && v != 0 }",
        "{ v: u64 | v < 100 }",
        "{ v: u64 | v == 7 }",
    ] {
        let outcome = check_refined(NONZERO, range, UNSIGNED);
        assert!(outcome.ok, "{range}\n{}", outcome.text);
    }
    for range in [
        LEVEL,
        "{ v: i32 | v > -128 }",
        "{ v: i32 | v != -2147483648 }",
        // A bound below `i32` holds every value.
        "{ v: i32 | v >= -9223372036854775808 }",
    ] {
        let outcome = check_refined(LEVEL, range, SIGNED);
        assert!(outcome.ok, "{range}\n{}", outcome.text);
    }
    // The result is a `Result`, not the bare scalar.
    let bare = "fn f(raw: u64) -> u64 eff [Ffi[Bridge]] { Bridge::bridge_nonzero(raw) }";
    let outcome = check_refined(NONZERO, NONZERO, bare);
    assert!(!outcome.ok, "accepted a refined result as its scalar");
}

#[test]
fn refined_scalar_results_without_one_interval_are_refused() {
    const SOURCE: &str = "fn f(raw: u64) -> u64 eff [Ffi[Bridge]] { \
        match Bridge::bridge_nonzero(raw) { Ok(n) => n, Err(e) => e.raw } }";
    for (range, why) in [
        // No value satisfies it.
        ("{ v: u64 | v != 0 && v == 0 }", "empty"),
        ("{ v: u64 | v < 0 }", "empty below the scalar"),
        (
            "{ v: u64 | v > 18446744073709551615 }",
            "empty above the scalar",
        ),
        // A hole inside the interval is not one interval.
        ("{ v: u64 | v != 5 }", "a hole"),
        // Only integer scalars, and only the binder, are compared.
        ("{ v: f64 | v != 0 }", "a float"),
        ("{ v: bool | v != 0 }", "a bool"),
        ("{ w: u64 | v != 0 }", "another name"),
        (
            "{ v: u64 | v > -1 }",
            "a negative bound on an unsigned scalar",
        ),
        ("{ v: u64 | v ! 0 }", "a lone bang"),
        ("{ v: u64 | v ! = 0 }", "a split operator"),
        ("{ v: u64 | v & v != 0 }", "a lone ampersand"),
        ("{ v: u64 | v }", "no comparison"),
    ] {
        let outcome = check_refined(NONZERO, range, SOURCE);
        assert!(!outcome.ok, "accepted {range} ({why})");
    }
    // A callback cannot return a checked value.
    const CALLBACK: &str = "sys library Callbacks (target = \"@TARGET@\", abi = \"@ABI@\", link = \"static\", name = \"c\", artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {
    callback Check(x: u64) -> ForeignVal[{ v: u64 | v != 0 }];
    fn go(retain f: Check) -> ForeignVal[i32];
}
";
    let outcome = ffi::check_copy(
        &package(),
        &[("sys/bridge.vsys", CALLBACK), (LIB, "fn f() -> u64 { 0 }")],
    );
    assert!(!outcome.ok, "accepted a refined callback result");
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn unsupported_vsys_forms_are_rejected_where_they_are_called() {
    let narrow =
        |source: &str| ffi::check_copy(&package(), &[("sys/bridge.vsys", NARROW), (LIB, source)]);
    let outcome = narrow("fn f() -> u64 eff [Ffi[Narrow]] { Narrow::gives_ptr(); 1 }");
    assert!(!outcome.ok, "accepted");
    assert!(
        outcome.text.contains("UnsupportedType: "),
        "{}",
        outcome.text
    );
    for source in [
        "fn f() -> u64 eff [Ffi[Narrow]] { Narrow::fine() }",
        // Narrow integers map to the source kind of the same name.
        "fn f() -> i32 eff [Ffi[Narrow]] { Narrow::takes_i32(1) }",
    ] {
        let outcome = narrow(source);
        assert!(outcome.ok, "{source}\n{}", outcome.text);
    }
}

#[test]
#[ignore = "#6504: the Rust-free `check` of .vsys packages is not complete yet"]
fn a_library_is_imported_once_and_a_vsys_must_parse() {
    // Two `.vsys` files naming the same library.
    let manifest = std::fs::read_to_string(package().join("Loom.toml"))
        .unwrap()
        .replace("sys/bridge.vsys", "sys/bridge.vsys\", \"sys/again.vsys");
    let again = std::fs::read_to_string(package().join("sys/bridge.vsys")).unwrap();
    let outcome = ffi::check_copy(
        &package(),
        &[
            ("Loom.toml", &manifest),
            ("sys/again.vsys", &again),
            (LIB, "fn f() -> u64 { 0 }"),
        ],
    );
    assert!(!outcome.ok, "accepted");
    assert!(
        outcome.text.contains("DuplicateLibrary: "),
        "{}",
        outcome.text
    );
    let outcome = ffi::check_copy(
        &package(),
        &[
            ("sys/bridge.vsys", "sys library"),
            (LIB, "fn f() -> u64 { 0 }"),
        ],
    );
    assert!(!outcome.ok, "accepted");
    assert!(outcome.text.contains("Vsys: "), "{}", outcome.text);
}
