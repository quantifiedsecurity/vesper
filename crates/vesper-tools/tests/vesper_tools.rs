//! The Vesper `vesper-<tool>` executables against what their Rust twins
//! printed (#6647, #6970).
//!
//! Each tool in [`TOOLS`] has a Vesper package under `packages/`. The test
//! builds it with the shipped compiler into `vesper-<tool>` and runs it on the
//! arguments and standard input of each case. The standard output, standard
//! error, exit status and written files must equal the checked-in answers of
//! the Rust tool (`goldens/<tool>.answers`, see [`golden`]). A tool whose
//! `rust` field is set (`simd`) is compared with that Rust binary of this
//! crate instead.
//!
//! The compiler is the one `vesper_tools::compiler::locate` finds
//! (`VESPER_COMPILER`, else `vesper` on `PATH`). Without one the test says so
//! and passes, unless it runs under Bazel (`TEST_SRCDIR` is set).
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The argument that stands for what the last `setup` command printed
/// (trimmed): the identity a `vesper-cas` ingestion reported.
const SETUP_OUTPUT: &str = "@SETUP_OUTPUT@";

/// One way of running a tool: in a fresh directory holding `files`, after
/// the `setup` runs (each a list of arguments, run first, their output not
/// compared), with these arguments and standard input. The bytes of every file
/// in `outputs` afterwards (or that it is missing) are compared too.
struct Case {
    setup: &'static [&'static [&'static str]],
    args: &'static [&'static str],
    stdin: &'static [u8],
    files: &'static [(&'static str, &'static [u8])],
    outputs: &'static [&'static str],
}

const fn args(args: &'static [&'static str]) -> Case {
    Case {
        setup: &[],
        args,
        stdin: b"",
        files: &[],
        outputs: &[],
    }
}

/// A run of `args` over `files`, reading back `outputs`.
const fn with_files(
    args: &'static [&'static str],
    files: &'static [(&'static str, &'static [u8])],
    outputs: &'static [&'static str],
) -> Case {
    Case {
        setup: &[],
        args,
        stdin: b"",
        files,
        outputs,
    }
}

/// A run of `args` over `files` after the `setup` runs.
const fn after(
    setup: &'static [&'static [&'static str]],
    args: &'static [&'static str],
    files: &'static [(&'static str, &'static [u8])],
    outputs: &'static [&'static str],
) -> Case {
    Case {
        setup,
        args,
        stdin: b"",
        files,
        outputs,
    }
}

/// A tool with a Vesper package: its name, the Rust binary while it is still
/// compared with one (else its goldens), the package directory under
/// `packages/` and the cases.
struct Tool {
    name: &'static str,
    rust: Option<&'static str>,
    package: &'static str,
    cases: &'static [Case],
    /// Cases built at run time, from tables of file contents.
    generated: fn() -> Vec<Case>,
}

/// No generated cases.
fn no_generated() -> Vec<Case> {
    Vec::new()
}

/// The audit cases that vary only in one input: each catalog, policy or
/// snapshot of the error tables, with the example for the other two.
fn audit_generated() -> Vec<Case> {
    fn leak(
        bytes: &'static [u8],
        at: usize,
        name: &'static str,
    ) -> &'static [(&'static str, &'static [u8])] {
        let mut files: [(&'static str, &'static [u8]); 3] = [
            (AUDIT_SNAPSHOT, AUDIT_SOLUTION_JSON),
            (AUDIT_CATALOG, AUDIT_CATALOG_JSON),
            (AUDIT_POLICY, AUDIT_POLICY_JSON),
        ];
        files[at] = (name, bytes);
        Box::leak(Box::new(files))
    }
    let mut cases = vec![];
    for (at, name, table) in [
        (0, AUDIT_SNAPSHOT, AUDIT_SNAPSHOT_ERRORS),
        (1, AUDIT_CATALOG, AUDIT_CATALOG_ERRORS),
        (2, AUDIT_POLICY, AUDIT_POLICY_ERRORS),
    ] {
        for bytes in table {
            cases.push(with_files(AUDIT_ARGS, leak(bytes, at, name), &[]));
        }
    }
    cases
}

const VALID: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
const UNSAMPLED: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-00";
const FLAG_BITS: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-ff";
const UPPERCASE: &str = "00-0AF7651916CD43DD8448EB211C80319C-b7ad6b7169203331-01";
const VERSION_ONE: &str = "01-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
const ZERO_TRACE: &str = "00-00000000000000000000000000000000-b7ad6b7169203331-01";
const ZERO_SPAN: &str = "00-0af7651916cd43dd8448eb211c80319c-0000000000000000-01";
const NO_HYPHEN: &str = "00_0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
const SECOND_HYPHEN: &str = "00-0af7651916cd43dd8448eb211c80319c_b7ad6b7169203331-01";
const THIRD_HYPHEN: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331_01";
const BAD_HEX_TRACE: &str = "00-0af7651916cd43dd8448eb211c80319g-b7ad6b7169203331-01";
const BAD_HEX_SPAN: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b716920333z-01";
const BAD_HEX_FLAGS: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-0g";
const BAD_VERSION_DIGIT: &str = "0x-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
const TOO_LONG: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01-extra";

const TRACEPARENT_CASES: &[Case] = &[
    args(&[VALID]),
    args(&[VALID, "--json"]),
    args(&["--json", VALID]),
    args(&[UNSAMPLED]),
    args(&[UNSAMPLED, "--json"]),
    args(&[FLAG_BITS, "--json"]),
    args(&[UPPERCASE]),
    args(&[UPPERCASE, "--json"]),
    args(&[VERSION_ONE, "--json"]),
    args(&[ZERO_TRACE, "--json"]),
    args(&[ZERO_SPAN, "--json"]),
    args(&[NO_HYPHEN]),
    args(&[SECOND_HYPHEN, "--json"]),
    args(&[THIRD_HYPHEN]),
    args(&[BAD_HEX_TRACE, "--json"]),
    args(&[BAD_HEX_SPAN]),
    args(&[BAD_HEX_FLAGS, "--json"]),
    args(&[BAD_VERSION_DIGIT, "--json"]),
    args(&[TOO_LONG, "--json"]),
    args(&["short"]),
    args(&["short", "--json"]),
    args(&[""]),
    args(&["", "--json"]),
    args(&[]),
    args(&["--json"]),
    args(&["--help"]),
    args(&["-h"]),
    args(&["--help", "--bogus"]),
    args(&["--bogus", "--help"]),
    args(&["-x"]),
    args(&["-x", "--json"]),
    args(&["--quote\"back\\slash"]),
    args(&["--quote\"back\\slash", "--json"]),
    args(&["--tab\there", "--json"]),
    args(&["--ünïcode", "--json"]),
    args(&[VALID, VALID]),
    args(&[VALID, VALID, "--json"]),
    args(&["--json", "--json", VALID]),
];

const EXECUTABLE_BYTES: &[u8] = b"vesper";
const ARTIFACT: &str = "artifact";
const ARTIFACT_REPORT: &str = "artifact.tee.json";
/// More than two BLAKE3 chunks of 1024 bytes, so the tree has an interior
/// node (the SHA-384 and SHA-512 inputs are 96 and 128 bytes whatever the
/// file holds).
const MULTI_CHUNK_BYTES: &[u8] = &[0xa5; 3000];

const TEE_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&["--help", "measure"]),
    args(&[]),
    args(&["measure"]),
    args(&["measure", "a", "b"]),
    args(&["other", "a"]),
    args(&["bogus"]),
    with_files(
        &["measure", ARTIFACT],
        &[(ARTIFACT, EXECUTABLE_BYTES)],
        &[ARTIFACT_REPORT],
    ),
    with_files(
        &["measure", ARTIFACT],
        &[(ARTIFACT, b"")],
        &[ARTIFACT_REPORT],
    ),
    with_files(
        &["measure", ARTIFACT],
        &[(ARTIFACT, MULTI_CHUNK_BYTES)],
        &[ARTIFACT_REPORT],
    ),
    with_files(
        &["measure", "./artifact"],
        &[(ARTIFACT, EXECUTABLE_BYTES)],
        &[ARTIFACT_REPORT],
    ),
    with_files(
        &["measure", "dir/artifact"],
        &[("dir/artifact", EXECUTABLE_BYTES)],
        &["dir/artifact.tee.json"],
    ),
    with_files(
        &["measure", "quote\"name"],
        &[("quote\"name", EXECUTABLE_BYTES)],
        &["quote\"name.tee.json"],
    ),
    with_files(&["measure", "missing"], &[], &["missing.tee.json"]),
    with_files(
        &["measure", "dir"],
        &[("dir/file", b"x")],
        &["dir.tee.json"],
    ),
];

const JSON_INPUT: &str = "input.json";
/// One byte past the CLI's 1 MiB bound.
const OVER_LIMIT_JSON: &[u8] = &[b' '; 1_048_577];
/// Exactly 1 MiB, so the size check passes and the parse fails.
const AT_LIMIT_JSON: &[u8] = &[b' '; 1_048_576];
/// Nesting of 64 arrays (the parser's depth budget) and of 65.
const DEPTH_64_JSON: &[u8] = &json_nested::<128>(64);
const DEPTH_65_JSON: &[u8] = &json_nested::<130>(65);

/// `depth` opening brackets then as many closing ones.
const fn json_nested<const N: usize>(depth: usize) -> [u8; N] {
    let mut bytes = [b']'; N];
    let mut at = 0;
    while at < depth {
        bytes[at] = b'[';
        at += 1;
    }
    bytes
}

/// A run of `args` over `input.json` holding `contents`.
macro_rules! json_case {
    ($args:expr, $contents:expr $(,)?) => {
        with_files($args, &[(JSON_INPUT, $contents)], &[])
    };
}

const JSON_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&["check", "--help"]),
    args(&[]),
    args(&["check"]),
    args(&["check", "--json"]),
    args(&["check", JSON_INPUT, "extra"]),
    args(&["check", JSON_INPUT, "--bogus"]),
    args(&["bogus", JSON_INPUT]),
    args(&["check", "missing.json"]),
    args(&["check", "missing.json", "--json"]),
    with_files(&["check", "dir"], &[("dir/file", b"1")], &[]),
    json_case!(&["check", JSON_INPUT], b"{\"a\":[1,2,{\"b\":null}]}"),
    json_case!(
        &["check", JSON_INPUT, "--json"],
        b"{\"a\":[1,2,{\"b\":null}]}",
    ),
    json_case!(&["check", "--json", JSON_INPUT], b"[true]"),
    json_case!(&["check", JSON_INPUT], b"\"text\""),
    json_case!(&["check", JSON_INPUT], b"-1.5e3"),
    json_case!(&["check", JSON_INPUT], b"null"),
    json_case!(&["check", JSON_INPUT], b"  \n true \n"),
    json_case!(&["check", JSON_INPUT], b""),
    json_case!(&["check", JSON_INPUT, "--json"], b""),
    json_case!(&["check", JSON_INPUT], b"[1,2"),
    json_case!(&["check", JSON_INPUT, "--json"], b"[1,2"),
    json_case!(&["check", JSON_INPUT], b"{\"a\":1,\"a\":2}"),
    json_case!(&["check", JSON_INPUT, "--json"], b"{\"a\":1,\"a\":2}"),
    json_case!(&["check", JSON_INPUT], b"{} x"),
    json_case!(&["check", JSON_INPUT], b"[01]"),
    json_case!(&["check", JSON_INPUT], b"\"\xff\""),
    json_case!(&["check", JSON_INPUT], b"\"\\q\""),
    json_case!(&["check", JSON_INPUT], b"\"\\ud800\""),
    json_case!(&["check", JSON_INPUT], OVER_LIMIT_JSON),
    json_case!(&["check", JSON_INPUT, "--json"], OVER_LIMIT_JSON),
    json_case!(&["check", JSON_INPUT], AT_LIMIT_JSON),
    json_case!(&["check", JSON_INPUT], DEPTH_64_JSON),
    json_case!(&["check", JSON_INPUT, "--json"], DEPTH_64_JSON),
    json_case!(&["check", JSON_INPUT], DEPTH_65_JSON),
];

const SEMVER_OLD: &str = "old.json";
const SEMVER_NEW: &str = "new.json";

/// A run of `args` over the interface files `old.json` and `new.json`.
macro_rules! semver_case {
    ($args:expr, $old:expr, $new:expr $(,)?) => {
        with_files($args, &[(SEMVER_OLD, $old), (SEMVER_NEW, $new)], &[])
    };
}

/// An interface file with this `semantics_version` and these `exports` and
/// `external_types` members.
macro_rules! sv_interface {
    ($semantics:literal, $exports:expr, $external:expr $(,)?) => {
        concat!(
            r#"{"schema_version":1,"semantics_version":"#,
            $semantics,
            r#","exports":{"#,
            $exports,
            r#"},"external_types":{"#,
            $external,
            "}}"
        )
        .as_bytes()
    };
}

const LOOM_TOML: &str = "Loom.toml";
const CATALOG_JSON: &str = "catalog.json";
const LOOM_LOCK: &str = "Loom.lock";
const OLD_LOCK: &str = "old.lock";
const APP_MANIFEST: &[u8] = br#"[package]
name = "@test/app"
version = "1.0.0"
edition = "2026"

[dependencies]
"@test/math" = { version = "^1", effects = [] }

[features.extra]
"#;
/// The same application with `Fs` allowed on its edge and its ceiling.
const FS_MANIFEST: &[u8] = br#"[package]
name = "@test/app"
version = "1.0.0"
edition = "2026"
capability_ceiling = ["Fs"]

[dependencies]
"@test/math" = { version = "^1", effects = ["Fs"] }

[features.extra]
"#;
/// Every table the manifest has, with a build metadata version and a native
/// requirement.
const BIG_MANIFEST_TEXT: &str = r#"[package]
name = "@test/app"
version = "1.0.0+build.5"
edition = "2026"
license = "MIT \"quoted\" é ☃ \u0001 \\ \t"
capability_ceiling = ["Fs", "Net"]
forbid_unsafe_ffi = false
vsys = ["a.vsys"]
objects = ["x.o"]

[dependencies]
"@test/math" = { version = "^1", effects = ["Fs"], features = ["fast"] }
"@test/opt" = { version = ">=1, <3", optional = true, features = ["a"] }
"@test/local" = { version = "*", path = "../local" }

[features.extra]
deps = ["@test/opt"]
enables_effects = ["Net"]
features = ["more"]
sys_deps = ["libz >=1.2"]

[features.more]

[build-sandbox]
script = "build.wasm"
wasi_read_paths = ["data"]
fuel_limit = 1000
allow_network = false

[verification]
export_lean4_specs = ["Spec"]
"#;
const BIG_MANIFEST: &[u8] = BIG_MANIFEST_TEXT.as_bytes();
const POLICY_MANIFEST: &[u8] = br#"[package]
name = "@test/app"
version = "1.0.0"
edition = "2026"

[resolver.policy]
optimize = ["zero_cve", "min_staleness"]
min_repro_attestations = 2
block_unvetted_namespaces = false
"#;
const UNSAT_MANIFEST: &[u8] = br#"[package]
name = "@test/app"
version = "1.0.0"
edition = "2026"

[dependencies]
"@test/math" = { version = "^3" }
"@test/none" = { version = "*" }
"#;
const CONFLICT_MANIFEST: &[u8] = br#"[package]
name = "@test/app"
version = "1.0.0"
edition = "2026"

[dependencies]
"@test/a" = { version = "*" }
"@test/b" = { version = "*" }
"@test/c" = { version = "*" }
"#;
const SYNTAX_MANIFEST: &[u8] = b"[package\nname = 1";
const UNKNOWN_FIELD_MANIFEST: &[u8] = br#"[package]
name = "@t/a"
version = "1.0.0"
edition = "2026"
bogus = 1
"#;
const BAD_NAME_MANIFEST: &[u8] = br#"[package]
name = "nope"
version = "1.0.0"
edition = "2026"
"#;
const BAD_VERSION_MANIFEST: &[u8] = br#"[package]
name = "@t/a"
version = "1.x"
edition = "2026"
"#;
/// Parses, then fails validation in several places.
const INVALID_MANIFEST: &[u8] = br#"[package]
name = "@t/a"
version = "1.0.0"
edition = "2026"
capability_ceiling = ["Bogus Cap"]

[features.f]
deps = ["@t/missing"]
features = ["nofeature"]
sys_deps = ["bad req"]

[build-sandbox]
allow_network = true
"#;
const NON_UTF8_MANIFEST: &[u8] = b"[package]\nname = \"@t/\xff\"\n";

/// A catalog of `@test/math` versions, each a bare package.
macro_rules! math_catalog {
    ($($version:literal),+) => {
        concat!(
            r#"{"schema_version":1,"packages":["#,
            math_catalog!(@list $($version),+),
            "]}"
        ).as_bytes()
    };
    (@list $first:literal $(, $rest:literal)*) => {
        concat!(
            r#"{"package":{"name":"@test/math","version":""#, $first, r#"","edition":"2026"}}"#
            $(, ",", r#"{"package":{"name":"@test/math","version":""#, $rest, r#"","edition":"2026"}}"#)*
        )
    };
}

const MATH_CATALOG: &[u8] = math_catalog!("1.0.0", "1.2.0", "2.0.0");
const LOW_CATALOG: &[u8] = math_catalog!("1.0.0");
const HIGH_CATALOG: &[u8] = br#"{"schema_version":1,"packages":[
 {"package":{"name":"@test/math","version":"1.0.0","edition":"2026"}},
 {"package":{"name":"@test/math","version":"1.5.0","edition":"2026","capability_ceiling":["Fs"]}}]}"#;
const FFI_CATALOG: &[u8] = br#"{"schema_version":1,"packages":[
 {"package":{"name":"@test/math","version":"1.0.0","edition":"2026"}},
 {"package":{"name":"@test/math","version":"1.5.0","edition":"2026","capability_ceiling":["Fs"],"forbid_unsafe_ffi":false}}]}"#;
const BIG_CATALOG: &[u8] = br#"{"schema_version":1,"packages":[
 {"package":{"name":"@test/math","version":"1.2.0","edition":"2026","capability_ceiling":["Fs"]},"features":{"fast":{}}},
 {"package":{"name":"@test/math","version":"1.1.0","edition":"2026"},"features":{"fast":{}}},
 {"package":{"name":"@test/opt","version":"1.1.0","edition":"2026","license":"Apache-2.0"},"features":{"a":{"enables_effects":[]}}},
 {"package":{"name":"@test/opt","version":"2.0.0","edition":"2026"},"features":{"a":{}},"dependencies":{"@test/math":{"version":"^1.1"}}},
 {"package":{"name":"@test/opt","version":"3.0.0","edition":"2026"}},
 {"package":{"name":"@test/local","version":"1.0.0","edition":"2026"},"build-sandbox":{"script":"s.wasm","wasi_read_paths":["x","y"],"fuel_limit":5,"allow_network":false},"verification":{"export_lean4_specs":["B","A"]}}
],"system_packages":[{"name":"libz","version":"1.3.0"},{"name":"libz","version":"1.2.0"},{"name":"libpng","version":"1.6.0"}]}"#;
const POLICY_CATALOG: &[u8] = br#"{"schema_version":1,"packages":[
 {"package":{"name":"@test/local","version":"1.0.0","edition":"2026"},"resolver":{"policy":{"optimize":["min_trust_cost"],"min_repro_attestations":null}}}]}"#;
const CONFLICT_CATALOG: &[u8] = br#"{"schema_version":1,"packages":[
 {"package":{"name":"@test/a","version":"1.0.0","edition":"2026"},"dependencies":{"@test/c":{"version":"^1"}}},
 {"package":{"name":"@test/a","version":"0.9.0","edition":"2026"},"dependencies":{"@test/c":{"version":"^1"}}},
 {"package":{"name":"@test/b","version":"1.0.0","edition":"2026"},"dependencies":{"@test/c":{"version":"^2"}}},
 {"package":{"name":"@test/b","version":"0.9.0","edition":"2026"},"dependencies":{"@test/c":{"version":"^2"}}},
 {"package":{"name":"@test/c","version":"1.0.0","edition":"2026"}},
 {"package":{"name":"@test/c","version":"2.0.0","edition":"2026"}}
]}"#;
const SYSTEM_CATALOG: &[u8] = br#"{"schema_version":1,"packages":[{"package":{"name":"@test/math","version":"1.0.0","edition":"2026"}}],"system_packages":[{"name":"libz","version":"1.3.0"}]}"#;
const DUPLICATE_SYSTEM_CATALOG: &[u8] = br#"{"schema_version":1,"packages":[{"package":{"name":"@test/math","version":"1.0.0","edition":"2026"}}],"system_packages":[{"name":"libz","version":"1.3.0"},{"name":"libz","version":"1.3.0"}]}"#;
const EMPTY_SYSTEM_NAME_CATALOG: &[u8] = br#"{"schema_version":1,"packages":[{"package":{"name":"@test/math","version":"1.0.0","edition":"2026"}}],"system_packages":[{"name":"","version":"1.3.0"}]}"#;
const ROOT_TWICE_CATALOG: &[u8] = br#"{"schema_version":1,"packages":[{"package":{"name":"@test/app","version":"1.0.0","edition":"2026"}},{"package":{"name":"@test/math","version":"1.0.0","edition":"2026"}}]}"#;
const SCHEMA_TWO_CATALOG: &[u8] = br#"{"schema_version":2,"packages":[{"package":{"name":"@test/math","version":"1.0.0","edition":"2026"}}]}"#;
const DUPLICATE_CANDIDATE_CATALOG: &[u8] = br#"{"schema_version":1,"packages":[{"package":{"name":"@test/math","version":"1.0.0","edition":"2026"}},{"package":{"name":"@test/math","version":"1.0.0","edition":"2026"}}]}"#;

/// A run over a catalog serde rejects.
macro_rules! bad_catalog {
    ($catalog:expr) => {
        resolve_case!(
            &["--catalog", CATALOG_JSON],
            &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, $catalog)],
        )
    };
}

macro_rules! app_manifest_json {
    () => {
        r#"{"package":{"name":"@test/app","version":"1.0.0","edition":"2026","license":null,"capability_ceiling":[],"forbid_unsafe_ffi":true},"features":{"extra":{"enables_effects":[],"deps":[],"features":[],"sys_deps":[]}},"dependencies":{"@test/math":{"version":"^1","effects":[],"optional":false,"features":[]}},"build-sandbox":null,"resolver":null,"verification":null}"#
    };
}

/// A lockfile of the application over `@test/math` at `$math`, with the
/// root requesting `$root_features`.
macro_rules! lock {
    ($root_features:literal, $math:literal) => {
        concat!(
            r#"{"schema_version":1,"roots":[{"name":"@test/app","version":"=1.0.0","features":"#,
            $root_features,
            r#"}],"packages":[{"manifest":"#,
            app_manifest_json!(),
            r#","features":[]},{"manifest":{"package":{"name":"@test/math","version":""#,
            $math,
            r#"","edition":"2026","license":null,"capability_ceiling":[],"forbid_unsafe_ffi":true},"features":{},"dependencies":{},"build-sandbox":null,"resolver":null,"verification":null},"features":[]}],"system_packages":[]}"#
        )
        .as_bytes()
    };
}

/// A function signature with these generics, parameters, result and
/// capabilities.
macro_rules! sv_signature {
    ($generics:expr, $params:expr, $result:expr, $caps:expr $(,)?) => {
        concat!(
            r#"{"generics":["#,
            $generics,
            r#"],"mode":"copy","parameters":["#,
            $params,
            r#"],"result":"#,
            $result,
            r#","result_mode":"copy","effects":{"capabilities":["#,
            $caps,
            r#"],"row_variables":[]}}"#
        )
    };
}

/// A function export `api::<name>`.
macro_rules! sv_function {
    ($name:literal, $signature:expr $(,)?) => {
        concat!(
            r#""api::"#,
            $name,
            r#"":{"declaration":"function","signature":"#,
            $signature,
            "}"
        )
    };
}

/// One parameter of a function, passing the whole value.
macro_rules! sv_param {
    ($pass:literal, $ty:expr $(,)?) => {
        concat!(
            r#"{"pass":""#,
            $pass,
            r#"","ty":"#,
            $ty,
            r#","projection":{"selection":"all"}}"#
        )
    };
}

macro_rules! sv_primitive {
    ($name:literal) => {
        concat!(r#"{"kind":"primitive","name":""#, $name, r#""}"#)
    };
}

macro_rules! sv_range {
    ($kind:literal, $min:literal, $max:literal) => {
        concat!(
            r#"{"kind":""#,
            $kind,
            r#"","min":"#,
            $min,
            r#","max":"#,
            $max,
            "}"
        )
    };
}

/// A capability `c1` of the effect `IO` with this ceiling.
macro_rules! sv_capability {
    ($ceiling:literal) => {
        concat!(
            r#"{"identity":"c1","effect":"IO","arguments":[],"resumption":"affine","ceiling":"#,
            $ceiling,
            "}"
        )
    };
}

/// A struct export `api::S` with these `fields` members.
macro_rules! sv_struct {
    ($fields:expr $(,)?) => {
        concat!(
            r#""api::S":{"declaration":"struct","generics":[],"mode":"copy","fields":{"#,
            $fields,
            "}}"
        )
    };
}

/// An enum export `api::E`, open or not, with these variants.
macro_rules! sv_enum {
    ($open:literal, $variants:expr $(,)?) => {
        concat!(
            r#""api::E":{"declaration":"enum","generics":[],"mode":"copy","open":"#,
            $open,
            r#","variants":{"#,
            $variants,
            "}}"
        )
    };
}

/// A function `api::f` over one `in` parameter.
macro_rules! sv_f {
    ($param:expr, $result:expr, $caps:expr $(,)?) => {
        sv_function!(
            "f",
            sv_signature!("", sv_param!("in", $param), $result, $caps)
        )
    };
}

macro_rules! sv_unit_function {
    ($name:literal) => {
        sv_function!($name, sv_signature!("", "", sv_primitive!("unit"), ""))
    };
}

const SV_EMPTY: &[u8] = sv_interface!("2", "", "");
const SV_F_U64: &[u8] = sv_interface!(
    "2",
    sv_f!(sv_primitive!("u64"), sv_primitive!("u64"), ""),
    ""
);
const SV_F_U64_G: &[u8] = sv_interface!(
    "2",
    concat!(
        sv_f!(sv_primitive!("u64"), sv_primitive!("u64"), ""),
        ",",
        sv_unit_function!("g")
    ),
    ""
);
const SV_F_BOOL: &[u8] = sv_interface!(
    "2",
    sv_f!(sv_primitive!("u64"), sv_primitive!("bool"), ""),
    ""
);
const SV_F_INOUT: &[u8] = sv_interface!(
    "2",
    sv_function!(
        "f",
        sv_signature!(
            "",
            sv_param!("inout", sv_primitive!("u64")),
            sv_primitive!("u64"),
            ""
        )
    ),
    ""
);
const SV_F_IO: &[u8] = sv_interface!(
    "2",
    sv_f!(
        sv_primitive!("u64"),
        sv_primitive!("u64"),
        sv_capability!("4")
    ),
    ""
);
const SV_F_IO_WIDE: &[u8] = sv_interface!(
    "2",
    sv_f!(
        sv_primitive!("u64"),
        sv_primitive!("u64"),
        sv_capability!("8")
    ),
    ""
);
const SV_F_RANGE: &[u8] = sv_interface!(
    "2",
    sv_f!(
        sv_range!("u64_range", "0", "9"),
        sv_range!("i64_range", "-3", "3"),
        ""
    ),
    ""
);
const SV_F_RANGE_WIDE: &[u8] = sv_interface!(
    "2",
    sv_f!(
        sv_range!("u64_range", "0", "99"),
        sv_range!("i64_range", "-9", "9"),
        ""
    ),
    ""
);
const SV_S_AB: &[u8] = sv_interface!(
    "2",
    sv_struct!(concat!(
        r#""visibility":"public","fields":{"a":"#,
        sv_primitive!("u64"),
        r#","b":"#,
        sv_primitive!("bool"),
        "}"
    )),
    ""
);
const SV_S_A: &[u8] = sv_interface!(
    "2",
    sv_struct!(concat!(
        r#""visibility":"public","fields":{"a":"#,
        sv_primitive!("u64"),
        "}"
    )),
    ""
);
const SV_S_CLOSED: &[u8] = sv_interface!("2", sv_struct!(r#""visibility":"closed""#), "");
const SV_E_AB: &[u8] = sv_interface!(
    "2",
    sv_enum!(
        "false",
        concat!(r#""A":[],"B":["#, sv_primitive!("u64"), "]")
    ),
    ""
);
const SV_E_ABC: &[u8] = sv_interface!(
    "2",
    sv_enum!(
        "false",
        concat!(r#""A":[],"B":["#, sv_primitive!("u64"), r#"],"C":[]"#)
    ),
    ""
);
const SV_E_AB_OPEN: &[u8] = sv_interface!(
    "2",
    sv_enum!(
        "true",
        concat!(r#""A":[],"B":["#, sv_primitive!("u64"), "]")
    ),
    ""
);
const SV_E_ABC_OPEN: &[u8] = sv_interface!(
    "2",
    sv_enum!(
        "true",
        concat!(r#""A":[],"B":["#, sv_primitive!("u64"), r#"],"C":[]"#)
    ),
    ""
);
const SV_UNSUPPORTED: &[u8] = sv_interface!(
    "2",
    r#""api::U":{"declaration":"unsupported","description":"impl of trait T for \"x\""}"#,
    ""
);
const SV_EXT: &[u8] = sv_interface!(
    "2",
    sv_f!(
        concat!(
            r#"{"kind":"named","name":"ext::T","arguments":["#,
            sv_primitive!("u8"),
            "]}"
        ),
        sv_primitive!("unit"),
        ""
    ),
    r#""ext::T":{"arity":1,"mode":"affine"}"#
);
const SV_EXT_LINEAR: &[u8] = sv_interface!(
    "2",
    sv_f!(
        concat!(
            r#"{"kind":"named","name":"ext::T","arguments":["#,
            sv_primitive!("u8"),
            "]}"
        ),
        sv_primitive!("unit"),
        ""
    ),
    r#""ext::T":{"arity":1,"mode":"linear"}"#
);
const SV_EFFECT: &[u8] = sv_interface!(
    "2",
    concat!(
        r#""api::Eff":{"declaration":"effect","generics":[],"sealed":false,"resumption":"affine","operations":{"ask":"#,
        sv_signature!("", "", sv_primitive!("u64"), ""),
        "}}"
    ),
    ""
);
const SV_TUPLE_FN: &[u8] = sv_interface!(
    "2",
    sv_function!(
        "h",
        sv_signature!(
            "",
            concat!(
                sv_param!(
                    "in",
                    concat!(
                        r#"{"kind":"tuple","elements":["#,
                        sv_primitive!("u8"),
                        ",",
                        sv_primitive!("string"),
                        "]}"
                    )
                ),
                ",",
                sv_param!(
                    "in",
                    concat!(
                        r#"{"kind":"function","signature":"#,
                        sv_signature!(
                            "",
                            sv_param!("in", sv_primitive!("u64")),
                            sv_primitive!("bool"),
                            ""
                        ),
                        "}"
                    )
                )
            ),
            sv_primitive!("never"),
            ""
        )
    ),
    ""
);
const SV_ROW: &[u8] = sv_interface!(
    "2",
    sv_function!(
        "r",
        sv_signature!(
            r#"{"kind":"row","minimum_resumption":"linear"},{"kind":"type","bound":"affine"}"#,
            "",
            sv_primitive!("unit"),
            ""
        )
    ),
    ""
);
const SV_OLD_SEMANTICS: &[u8] = sv_interface!("1", sv_unit_function!("f"), "");

const SEMVER_CASES: &[Case] = &[
    semver_case!(&["--help"], SV_F_U64, SV_F_U64_G),
    semver_case!(&["-h"], SV_F_U64, SV_F_U64_G),
    semver_case!(&["--help", "--bogus"], SV_F_U64, SV_F_U64_G),
    semver_case!(&["--bogus", "--help"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, SEMVER_NEW], SV_F_U64, SV_F_U64_G),
    semver_case!(&["--bogus"], SV_F_U64, SV_F_U64_G),
    semver_case!(&["-x", SEMVER_OLD, SEMVER_NEW], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--new-version"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--new-version", "1.0.0"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--old-version", "1.0.1"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--new-version", "1.0.0", "--new-version", "1.0.1"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "--json"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json", "--json"], SV_F_U64, SV_F_U64_G),
    semver_case!(&["--json", SEMVER_OLD, SEMVER_NEW], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, "--old-version", "1.0.0", "--new-version", "1.0.1", SEMVER_NEW], SV_F_U64, SV_F_U64_G),
    semver_case!(&["--quote\"back\\slash", SEMVER_OLD, SEMVER_NEW], SV_F_U64, SV_F_U64_G),
    semver_case!(&["--ünï", SEMVER_OLD, SEMVER_NEW], SV_F_U64, SV_F_U64_G),
    semver_case!(&["missing.json", SEMVER_NEW], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, "missing.json"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, "missing.json", "--json"], SV_F_U64, SV_F_U64),
    semver_case!(&[".", SEMVER_NEW], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, "."], SV_F_U64, SV_F_U64),
    with_files(&["dir", SEMVER_NEW], &[("dir/x", b"1"), (SEMVER_NEW, SV_EMPTY)], &[]),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_EMPTY, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_EMPTY, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_F_U64_G, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_F_U64_G, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_F_U64, SV_F_BOOL),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_F_U64, SV_F_BOOL),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_F_INOUT, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_F_INOUT, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_F_U64, SV_F_INOUT),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_F_U64, SV_F_INOUT),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_F_IO, SV_F_IO_WIDE),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_F_IO, SV_F_IO_WIDE),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_F_IO_WIDE, SV_F_IO),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_F_IO_WIDE, SV_F_IO),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_F_RANGE, SV_F_RANGE_WIDE),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_F_RANGE, SV_F_RANGE_WIDE),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_F_RANGE_WIDE, SV_F_RANGE),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_F_RANGE_WIDE, SV_F_RANGE),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_S_AB, SV_S_A),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_S_AB, SV_S_A),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_S_A, SV_S_AB),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_S_A, SV_S_AB),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_S_AB, SV_S_CLOSED),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_S_AB, SV_S_CLOSED),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_E_AB, SV_E_ABC),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_E_AB, SV_E_ABC),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_E_ABC, SV_E_AB),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_E_ABC, SV_E_AB),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_E_AB_OPEN, SV_E_ABC_OPEN),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_E_AB_OPEN, SV_E_ABC_OPEN),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_UNSUPPORTED, SV_UNSUPPORTED),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_UNSUPPORTED, SV_UNSUPPORTED),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_EXT, SV_EXT_LINEAR),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_EXT, SV_EXT_LINEAR),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_EXT_LINEAR, SV_EXT),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_EXT_LINEAR, SV_EXT),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_EFFECT, SV_EFFECT),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_EFFECT, SV_EFFECT),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_TUPLE_FN, SV_TUPLE_FN),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_TUPLE_FN, SV_TUPLE_FN),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_ROW, SV_ROW),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_ROW, SV_ROW),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_OLD_SEMANTICS, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_OLD_SEMANTICS, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_EMPTY, SV_EMPTY),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], SV_EMPTY, SV_EMPTY),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "1.1.0"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json", "--old-version", "1.0.0", "--new-version", "1.1.0"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "1.0.1"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json", "--old-version", "1.0.0", "--new-version", "1.0.1"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "2.0.0"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json", "--old-version", "1.0.0", "--new-version", "2.0.0"], SV_F_U64, SV_F_U64_G),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "1.1.0"], SV_F_U64_G, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json", "--old-version", "1.0.0", "--new-version", "1.1.0"], SV_F_U64_G, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "2.0.0"], SV_F_U64_G, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json", "--old-version", "1.0.0", "--new-version", "2.0.0"], SV_F_U64_G, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.2.3", "--new-version", "2.0.0"], SV_F_INOUT, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json", "--old-version", "1.2.3", "--new-version", "2.0.0"], SV_F_INOUT, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "1.0.0"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json", "--old-version", "1.0.0", "--new-version", "1.0.0"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.2.3", "--new-version", "1.2.0"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "0.1.0", "--new-version", "0.2.0"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0-alpha", "--new-version", "1.0.0"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "1.0.0-rc.1"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0+build.5", "--new-version", "1.0.0+build.6"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "9.0.0"], SV_UNSUPPORTED, SV_UNSUPPORTED),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.9.9", "--new-version", "2.0.0"], SV_F_U64, SV_F_BOOL),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.x", "--new-version", "1.0.1"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "1.0"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "", "--new-version", "1.0.1"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "01.0.0"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "1.0.0-"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "99999999999999999999.0.0"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "1.0.0-01"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "v1.0.0", "--new-version", "1.0.1"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "1.0.1 "], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "1.0.é"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0", "--new-version", "1.0.0+"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "1.0.0-a..b", "--new-version", "1.0.0"], SV_F_U64, SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b" ", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"[]", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"null", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"1", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"\"s\"", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"[1,2,{},{}]", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"[1,2,{},{},5]", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"[1,2,{}]", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"[1,2,[],{}]", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{},\"external_types\":{}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{},\"external_types\":{}} x", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{},\"external_types\":{},}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"schema_version\":1,\"semantics_version\":2,\"exports\":{},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{},\"external_types\":{},\"extra\":1}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":\"1\",\"semantics_version\":2,\"exports\":{},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1.5,\"semantics_version\":2,\"exports\":{},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":4294967296,\"semantics_version\":2,\"exports\":{},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":-1,\"semantics_version\":2,\"exports\":{},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1e400,\"semantics_version\":2,\"exports\":{},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":01,\"semantics_version\":2,\"exports\":{},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":[],\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"declaration\":\"function\"}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"declaration\":\"bogus\"}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"description\":\"x\"}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"declaration\":\"unsupported\",\"description\":\"x\"},\"a\":{\"declaration\":\"unsupported\",\"description\":\"y\"}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{},\"external_types\":{\"T\":{\"arity\":-1,\"mode\":\"copy\"}}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{},\"external_types\":{\"T\":{\"arity\":1,\"mode\":\"bogus\"}}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{},\"external_types\":{\"T\":[1,\"copy\"]}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{},\"external_types\":{\"T\":[1]}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"declaration\":\"enum\",\"generics\":[],\"mode\":\"copy\",\"open\":false,\"variants\":{\"A\":[{\"kind\":\"primitive\",\"name\":\"nope\"}]}}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"declaration\":\"enum\",\"generics\":[],\"mode\":\"copy\",\"open\":false,\"variants\":{\"A\":[],\"A\":[]}}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"declaration\":\"struct\",\"generics\":[],\"mode\":\"copy\",\"fields\":{\"visibility\":\"public\",\"fields\":{\"x\":{\"kind\":\"i64_range\",\"min\":1.5,\"max\":2}}}}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"declaration\":\"struct\",\"generics\":[],\"mode\":\"copy\",\"fields\":{\"visibility\":\"closed\",\"fields\":{}}}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"declaration\":\"unsupported\",\"description\":\"\\ud800\"}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"declaration\":\"unsupported\",\"description\":\"\\q\"}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"declaration\":\"unsupported\",\"description\":\"\xff\"}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{\"a\":{\"declaration\":\"unsupported\",\"description\":\"tab\there\"}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"\xef\xbb\xbf{\"schema_version\":1,\"semantics_version\":2,\"exports\":{},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"schema_version\":1,\n  \"semantics_version\":2,\n  \"exports\":{\"a\":{\"declaration\":\"unsupported\",\n \"description\":}},\"external_types\":{}}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], SV_F_U64, b"{\"schema_version\":1,\"semantics_version\":2,\"exports\":{},\"external_types\":{"),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--json"], b"{\"bogus\":1}", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"{\"bogus\":1}", b"{\"also\":1}"),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW, "--old-version", "x", "--new-version", "y"], b"[", SV_F_U64),
    semver_case!(&[SEMVER_OLD, SEMVER_NEW], b"[1,2,{\"api::f\":{\"declaration\":\"function\",\"signature\":{\"generics\":[],\"mode\":\"copy\",\"parameters\":[],\"result\":{\"kind\":\"primitive\",\"name\":\"unit\"},\"result_mode\":\"copy\",\"effects\":{\"capabilities\":[],\"row_variables\":[]}}}},{}]", SV_F_U64),
];

const LOCK: &str = "Loom.lock";
const CUSTOM_LOCK: &str = "custom.lock";
/// The CLI test snapshot: a root with an escaped license, a feature that
/// brings a native requirement, a dependency cycle, reserved and third-party
/// `std/lib` names, an unused package and an unused native selection.
const FULL_SNAPSHOT: &[u8] = br#"{"schema_version":1,"roots":[{"name":"@test/app","version":"^1"}],"packages":[{"manifest":{"package":{"name":"@test/app","version":"1.0.0+build","edition":"2026","license":"custom \"license\"\nnotes","capability_ceiling":["Storage"]},"dependencies":{"@test/a":{"version":"^1","effects":["Storage"],"features":["native"]},"@test/b":{"version":"^1","effects":[]},"@std/lib":{"version":"^1","effects":[]},"std/lib":{"version":"^1","effects":[]}}}},{"manifest":{"package":{"name":"@test/a","version":"1.0.0+build","edition":"2026","capability_ceiling":["Storage"]},"features":{"native":{"sys_deps":["libstdc++ ^2"]}},"dependencies":{"@test/c":{"version":"^1","effects":[]}}},"features":["native"]},{"manifest":{"package":{"name":"@test/b","version":"1.0.0+build","edition":"2026"},"dependencies":{"@test/c":{"version":"^1","effects":[]}}}},{"manifest":{"package":{"name":"@test/c","version":"1.0.0+build","edition":"2026"},"dependencies":{"@test/b":{"version":"^1","effects":[]}}}},{"manifest":{"package":{"name":"@std/lib","version":"1.0.0+build","edition":"2026"}}},{"manifest":{"package":{"name":"std/lib","version":"1.0.0+build","edition":"2026"}}},{"manifest":{"package":{"name":"@test/unused","version":"1.0.0+build","edition":"2026","capability_ceiling":["Net"]}}}],"system_packages":[{"name":"libstdc++","version":"2.1.0+abi"},{"name":"unused_sys","version":"9.0.0"}]}"#;
/// The smallest valid snapshot.
const MINIMAL_SNAPSHOT: &[u8] = br#"{"schema_version":1,"roots":[{"name":"@t/app","version":"^1"}],"packages":[{"manifest":{"package":{"name":"@t/app","version":"1.0.0","edition":"2026"}}}]}"#;
/// The same snapshot pretty-printed, with the members in another order.
const PRETTY_SNAPSHOT: &[u8] = b"{\n  \"packages\": [\n    {\n      \"manifest\": {\n        \"package\": {\n          \"edition\": \"2026\",\n          \"version\": \"1.0.0\",\n          \"name\": \"@t/app\"\n        }\n      }\n    }\n  ],\n  \"roots\": [{\"version\": \"^1\", \"name\": \"@t/app\"}],\n  \"schema_version\": 1\n}\n";
/// Two roots (one asks for a feature), pre-release and build versions, a
/// license with a control character and non-ASCII text, a native name that
/// needs percent-encoding, features that enable dependencies and effects.
const RICH_SNAPSHOT: &[u8] = "{\"schema_version\":1,\"roots\":[{\"name\":\"@acme/tool\",\"version\":\"^1.2.3-alpha\",\"features\":[\"extra\"]},{\"name\":\"@acme/other\",\"version\":\"~2.1\"}],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@acme/tool\",\"version\":\"1.2.3-alpha.1+build.5\",\"edition\":\"2026\",\"license\":\"日本 \\u0001 tab\\t \\\\ MIT\",\"capability_ceiling\":[\"Net\",\"Storage\"],\"forbid_unsafe_ffi\":false},\"features\":{\"extra\":{\"enables_effects\":[\"Net\"],\"deps\":[\"@acme/opt\"],\"sys_deps\":[\"libc++ >=1\",\"zlib ^1.2\"]}},\"dependencies\":{\"@acme/opt\":{\"version\":\"*\",\"effects\":[\"Net\"],\"optional\":true},\"@acme/other\":{\"version\":\"^2\",\"effects\":[\"Storage\"],\"features\":[\"b\",\"a\"]}}},\"features\":[\"extra\"]},{\"manifest\":{\"package\":{\"name\":\"@acme/other\",\"version\":\"2.1.9\",\"edition\":\"2026\",\"capability_ceiling\":[\"Storage\"]},\"features\":{\"a\":{},\"b\":{}}}},{\"manifest\":{\"package\":{\"name\":\"@acme/opt\",\"version\":\"0.0.1\",\"edition\":\"2026\",\"capability_ceiling\":[\"Net\"]}}}],\"system_packages\":[{\"name\":\"zlib\",\"version\":\"1.2.13\"},{\"name\":\"libc++\",\"version\":\"17.0.6+x\"}]}".as_bytes();
const EMPTY_ROOTS_SNAPSHOT: &[u8] = br#"{"schema_version":1,"roots":[],"packages":[]}"#;
const MISSING_DEPENDENCY_SNAPSHOT: &[u8] = br#"{"schema_version":1,"roots":[{"name":"@t/app","version":"^1"}],"packages":[{"manifest":{"package":{"name":"@t/app","version":"1.0.0","edition":"2026"},"dependencies":{"@t/gone":{"version":"^1"}}}}]}"#;
const MISSING_ROOT_SNAPSHOT: &[u8] =
    br#"{"schema_version":1,"roots":[{"name":"@t/app","version":"^1"}],"packages":[]}"#;
const VERSION_MISMATCH_SNAPSHOT: &[u8] = br#"{"schema_version":1,"roots":[{"name":"@t/app","version":"^2"}],"packages":[{"manifest":{"package":{"name":"@t/app","version":"1.0.0","edition":"2026"}}}]}"#;
const ESCALATION_SNAPSHOT: &[u8] = br#"{"schema_version":1,"roots":[{"name":"@t/app","version":"^1"}],"packages":[{"manifest":{"package":{"name":"@t/app","version":"1.0.0","edition":"2026"},"dependencies":{"@t/lib":{"version":"^1","effects":[]}}}},{"manifest":{"package":{"name":"@t/lib","version":"1.0.0","edition":"2026","capability_ceiling":["Net"]}}}]}"#;
const DUPLICATE_PACKAGE_SNAPSHOT: &[u8] = br#"{"schema_version":1,"roots":[{"name":"@t/app","version":"^1"}],"packages":[{"manifest":{"package":{"name":"@t/app","version":"1.0.0","edition":"2026"}}},{"manifest":{"package":{"name":"@t/app","version":"1.0.1","edition":"2026"}}}]}"#;
const MISSING_NATIVE_SNAPSHOT: &[u8] = br#"{"schema_version":1,"roots":[{"name":"@t/app","version":"^1","features":["n"]}],"packages":[{"manifest":{"package":{"name":"@t/app","version":"1.0.0","edition":"2026"},"features":{"n":{"sys_deps":["ssl ^3"]}}},"features":["n"]}]}"#;
const UNSAFE_FFI_SNAPSHOT: &[u8] = br#"{"schema_version":1,"roots":[{"name":"@t/app","version":"^1"}],"packages":[{"manifest":{"package":{"name":"@t/app","version":"1.0.0","edition":"2026"},"dependencies":{"@t/ffi":{"version":"^1"}}}},{"manifest":{"package":{"name":"@t/ffi","version":"1.0.0","edition":"2026","forbid_unsafe_ffi":false}}}]}"#;
const BAD_NAME_SNAPSHOT: &[u8] =
    br#"{"schema_version":1,"roots":[{"name":"bad","version":"^1"}],"packages":[]}"#;
const BAD_VERSION_SNAPSHOT: &[u8] = br#"{"schema_version":1,"roots":[{"name":"@t/app","version":"^1"}],"packages":[{"manifest":{"package":{"name":"@t/app","version":"1.0","edition":"2026"}}}]}"#;
const UNKNOWN_FIELD_SNAPSHOT: &[u8] =
    br#"{"schema_version":1,"roots":[],"packages":[],"extra":true}"#;
const MISSING_FIELD_SNAPSHOT: &[u8] = br#"{"schema_version":1,"packages":[]}"#;
const WRONG_TYPE_SNAPSHOT: &[u8] = br#"{"schema_version":"1","roots":[],"packages":[]}"#;

const SBOM_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&["--help", "--bogus"]),
    args(&["--bogus", "--help"]),
    args(&["-x"]),
    args(&["-"]),
    args(&["a", "b"]),
    args(&["a", "--help"]),
    args(&["a", "b", "--help"]),
    args(&["--bogus", "a", "b"]),
    args(&["--quote\"back\\slash"]),
    args(&["missing.lock"]),
    args(&[""]),
    args(&[]),
    with_files(&["dir"], &[("dir/file", b"1")], &[]),
    with_files(&[], &[(LOCK, FULL_SNAPSHOT)], &[]),
    with_files(&[LOCK], &[(LOCK, FULL_SNAPSHOT)], &[]),
    with_files(&[CUSTOM_LOCK], &[(CUSTOM_LOCK, FULL_SNAPSHOT)], &[]),
    with_files(&["sub/Loom.lock"], &[("sub/Loom.lock", FULL_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, MINIMAL_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, PRETTY_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, RICH_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, EMPTY_ROOTS_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, MISSING_DEPENDENCY_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, MISSING_ROOT_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, VERSION_MISMATCH_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, ESCALATION_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, DUPLICATE_PACKAGE_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, MISSING_NATIVE_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, UNSAFE_FFI_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, BAD_NAME_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, BAD_VERSION_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, UNKNOWN_FIELD_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, MISSING_FIELD_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, WRONG_TYPE_SNAPSHOT)], &[]),
    with_files(&[], &[(LOCK, b"")], &[]),
    with_files(&[], &[(LOCK, b"{")], &[]),
    with_files(&[], &[(LOCK, b"[]")], &[]),
    with_files(&[], &[(LOCK, b"null")], &[]),
    with_files(&[], &[(LOCK, b"{} x")], &[]),
    with_files(&[], &[(LOCK, b"\xff")], &[]),
];

const STORE: &str = "store";
const SOURCE_FILE: &str = "a.txt";
const SOURCE_BYTES: &[u8] = b"hello\n";
const TREE_FILES: &[(&str, &[u8])] = &[
    ("tree/a.txt", b"alpha\n"),
    ("tree/sub/b.bin", &[0, 1, 2, 255, 254]),
    ("tree/sub/deeper/c.txt", b"gamma"),
    ("tree/empty.txt", b""),
    ("tree/\u{e9}t\u{e9}.txt", b"accent"),
];
const COLLIDING_TREE_FILES: &[(&str, &[u8])] =
    &[("tree/Name.txt", b"one"), ("tree/name.txt", b"two")];
/// More than one 64 KiB read, so the ingestion streams.
const LARGE_BYTES: &[u8] = &[0x5c; 200_000];
const ZERO_BLOB_ID: &str =
    "b3v1:source:blob:0000000000000000000000000000000000000000000000000000000000000000";
const ZERO_TREE_ID: &str =
    "b3v1:source:tree:0000000000000000000000000000000000000000000000000000000000000000";
const PUT_SOURCE_BLOB: &[&str] = &[
    "put-blob",
    SOURCE_FILE,
    "--domain",
    "source",
    "--store",
    STORE,
];
const PUT_SOURCE_TREE: &[&str] = &["put-tree", "tree", "--domain", "source", "--store", STORE];
const MATERIALIZED_FILES: &[&str] = &[
    "dest/a.txt",
    "dest/sub/b.bin",
    "dest/sub/deeper/c.txt",
    "dest/empty.txt",
    "dest/\u{e9}t\u{e9}.txt",
];

const STORE_LAYOUT: &[u8] = b"vesper-loom-cas layout 1\n";
const HELLO_ID: &str =
    "b3v1:source:blob:5f24e5d57479f94f4891d9b41a920e0831148323a1f2d429d054fa9ada50349d";
const HELLO_OBJECT: &str = "store/objects/v1/source/blob/5f/5f24e5d57479f94f4891d9b41a920e0831148323a1f2d429d054fa9ada50349d";
/// A store whose one object holds other bytes than its name says.
const CORRUPT_STORE: &[(&str, &[u8])] = &[
    ("store/LAYOUT", STORE_LAYOUT),
    (HELLO_OBJECT, b"not hello"),
    (SOURCE_FILE, SOURCE_BYTES),
];
const EMPTY_STORE: &[(&str, &[u8])] =
    &[("store/LAYOUT", STORE_LAYOUT), (SOURCE_FILE, SOURCE_BYTES)];

const CAS_CASES: &[Case] = &[
    with_files(
        &["verify", HELLO_ID, "--store", STORE],
        CORRUPT_STORE,
        &[HELLO_OBJECT],
    ),
    with_files(&["verify", HELLO_ID, "--store", STORE], EMPTY_STORE, &[]),
    with_files(PUT_SOURCE_BLOB, CORRUPT_STORE, &[HELLO_OBJECT]),
    with_files(PUT_SOURCE_BLOB, EMPTY_STORE, &[HELLO_OBJECT]),
    with_files(
        &["verify", HELLO_ID, "--store", STORE],
        &[("store/LAYOUT", b"vesper-loom-cas layout 2\n")],
        &[],
    ),
    args(&["--help"]),
    args(&["-h"]),
    args(&["put-blob", "--help"]),
    args(&["--help", "put-blob"]),
    args(&[]),
    args(&["bogus"]),
    args(&["--store"]),
    args(&["--store", STORE]),
    args(&["--bogus"]),
    args(&["--"]),
    args(&["put-blob", "--domain"]),
    args(&["put-blob", SOURCE_FILE, "--store", STORE]),
    args(&["put-blob", SOURCE_FILE, "--domain", "source"]),
    args(&[
        "put-blob",
        SOURCE_FILE,
        "--domain",
        "bogus",
        "--store",
        STORE,
    ]),
    args(&["put-blob", "--domain", "source", "--store", STORE]),
    args(&["put-blob", "a", "b", "--domain", "source", "--store", STORE]),
    args(&[
        "put-blob",
        SOURCE_FILE,
        "--domain",
        "source",
        "--store",
        STORE,
        "--copy",
    ]),
    args(&[
        "put-blob",
        SOURCE_FILE,
        "--domain",
        "source",
        "--store",
        STORE,
        "--store",
        "other",
    ]),
    with_files(PUT_SOURCE_BLOB, &[(SOURCE_FILE, SOURCE_BYTES)], &[]),
    with_files(
        &[
            "put-blob",
            SOURCE_FILE,
            "--domain",
            "source",
            "--store",
            STORE,
            "--json",
        ],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    with_files(
        &[
            "put-blob",
            SOURCE_FILE,
            "--domain",
            "interface",
            "--store",
            STORE,
            "--json",
        ],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    with_files(
        &[
            "put-blob",
            SOURCE_FILE,
            "--domain",
            "artifact",
            "--store",
            STORE,
        ],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    with_files(
        &[
            "put-blob",
            "--store",
            STORE,
            SOURCE_FILE,
            "--domain",
            "source",
        ],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    with_files(
        &["put-blob", SOURCE_FILE, "--domain=source", "--store", STORE],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    with_files(
        &[
            "put-blob", "--", "-dash", "--domain", "source", "--store", STORE,
        ],
        &[("-dash", SOURCE_BYTES)],
        &[],
    ),
    with_files(
        &[
            "put-blob",
            SOURCE_FILE,
            "--domain",
            "source",
            "--store",
            STORE,
            "--json",
        ],
        &[(SOURCE_FILE, b"")],
        &[],
    ),
    with_files(
        &[
            "put-blob",
            SOURCE_FILE,
            "--domain",
            "source",
            "--store",
            STORE,
            "--json",
        ],
        &[(SOURCE_FILE, LARGE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &[
            "put-blob",
            SOURCE_FILE,
            "--domain",
            "source",
            "--store",
            STORE,
            "--json",
        ],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &[
            "put-blob",
            SOURCE_FILE,
            "--domain",
            "artifact",
            "--store",
            STORE,
            "--json",
        ],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    with_files(PUT_SOURCE_BLOB, &[], &[]),
    with_files(PUT_SOURCE_BLOB, &[("a.txt/inner", b"x")], &[]),
    with_files(
        &["put-blob", "store", "--domain", "source", "--store", STORE],
        &[("store/LAYOUT", b"not a store")],
        &[],
    ),
    with_files(
        &[
            "put-blob",
            SOURCE_FILE,
            "--domain",
            "source",
            "--store",
            "plain",
        ],
        &[
            (SOURCE_FILE, SOURCE_BYTES),
            ("plain", b"a file, not a directory"),
        ],
        &[],
    ),
    with_files(PUT_SOURCE_TREE, TREE_FILES, &[]),
    with_files(
        &[
            "put-tree",
            "tree",
            "--domain",
            "interface",
            "--store",
            STORE,
            "--json",
        ],
        TREE_FILES,
        &[],
    ),
    with_files(
        &[
            "put-tree", "./tree/", "--domain", "source", "--store", STORE, "--json",
        ],
        TREE_FILES,
        &[],
    ),
    after(
        &[PUT_SOURCE_TREE],
        &[
            "put-tree", "tree", "--domain", "source", "--store", STORE, "--json",
        ],
        TREE_FILES,
        &[],
    ),
    with_files(
        &[
            "put-tree",
            "tree",
            "--domain",
            "source",
            "--store",
            "tree/store",
        ],
        TREE_FILES,
        &[],
    ),
    with_files(
        &["put-tree", ".", "--domain", "source", "--store", STORE],
        TREE_FILES,
        &[],
    ),
    with_files(
        &[
            "put-tree",
            "tree",
            "--domain",
            "source",
            "--store",
            "tree/../store",
        ],
        TREE_FILES,
        &[],
    ),
    with_files(PUT_SOURCE_TREE, COLLIDING_TREE_FILES, &[]),
    with_files(PUT_SOURCE_TREE, &[("tree/placeholder", b"")], &[]),
    with_files(
        &[
            "put-tree", "missing", "--domain", "source", "--store", STORE,
        ],
        &[],
        &[],
    ),
    with_files(
        &[
            "put-tree",
            SOURCE_FILE,
            "--domain",
            "source",
            "--store",
            STORE,
        ],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", SETUP_OUTPUT, "--store", STORE],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", SETUP_OUTPUT, "--store", STORE, "--json"],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_TREE],
        &["verify", SETUP_OUTPUT, "--store", STORE, "--json"],
        TREE_FILES,
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", ZERO_BLOB_ID, "--store", STORE],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", ZERO_TREE_ID, "--store", STORE],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", "not-an-id", "--store", STORE],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", "b3v1:source:blob:abcd", "--store", STORE],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", "b3v2:source:blob:00", "--store", STORE],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", "b3v1:other:blob:00", "--store", STORE],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &[
            "verify",
            SETUP_OUTPUT,
            "--store",
            STORE,
            "--domain",
            "source",
        ],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", SETUP_OUTPUT, "--store", "missing"],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", SETUP_OUTPUT],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", SETUP_OUTPUT, "extra", "--store", STORE],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["verify", SETUP_OUTPUT, "--store", STORE, "--copy"],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &[],
    ),
    after(
        &[PUT_SOURCE_TREE],
        &["materialize", SETUP_OUTPUT, "dest", "--store", STORE],
        TREE_FILES,
        MATERIALIZED_FILES,
    ),
    after(
        &[PUT_SOURCE_TREE],
        &[
            "materialize",
            SETUP_OUTPUT,
            "dest",
            "--store",
            STORE,
            "--json",
        ],
        TREE_FILES,
        MATERIALIZED_FILES,
    ),
    after(
        &[PUT_SOURCE_TREE],
        &[
            "materialize",
            SETUP_OUTPUT,
            "dest",
            "--store",
            STORE,
            "--copy",
            "--json",
        ],
        TREE_FILES,
        MATERIALIZED_FILES,
    ),
    after(
        &[PUT_SOURCE_TREE],
        &[
            "materialize",
            SETUP_OUTPUT,
            "deep/er/dest",
            "--store",
            STORE,
        ],
        TREE_FILES,
        &["deep/er/dest/a.txt"],
    ),
    after(
        &[PUT_SOURCE_TREE],
        &["materialize", SETUP_OUTPUT, "dest", "--store", STORE],
        &[("tree/a.txt", b"alpha\n"), ("dest/old", b"kept")],
        &["dest/old", "dest/a.txt"],
    ),
    after(
        &[PUT_SOURCE_TREE],
        &["materialize", SETUP_OUTPUT, "tree", "--store", STORE],
        &[("tree/a.txt", b"alpha\n")],
        &["tree/a.txt"],
    ),
    after(
        &[PUT_SOURCE_BLOB],
        &["materialize", SETUP_OUTPUT, "dest", "--store", STORE],
        &[(SOURCE_FILE, SOURCE_BYTES)],
        &["dest"],
    ),
    after(
        &[PUT_SOURCE_TREE],
        &["materialize", ZERO_TREE_ID, "dest", "--store", STORE],
        &[("tree/a.txt", b"alpha\n")],
        &["dest"],
    ),
    after(
        &[PUT_SOURCE_TREE],
        &["materialize", SETUP_OUTPUT, "--store", STORE],
        &[("tree/a.txt", b"alpha\n")],
        &[],
    ),
    after(
        &[PUT_SOURCE_TREE],
        &[
            "materialize",
            SETUP_OUTPUT,
            "dest",
            "extra",
            "--store",
            STORE,
        ],
        &[("tree/a.txt", b"alpha\n")],
        &["dest"],
    ),
    after(
        &[PUT_SOURCE_TREE],
        &["materialize", SETUP_OUTPUT, "dest", "--store", "missing"],
        &[("tree/a.txt", b"alpha\n")],
        &["dest"],
    ),
    after(
        &[PUT_SOURCE_TREE],
        &[
            "materialize",
            SETUP_OUTPUT,
            "dest",
            "--store",
            STORE,
            "--domain",
            "source",
        ],
        &[("tree/a.txt", b"alpha\n")],
        &["dest"],
    ),
    after(
        &[PUT_SOURCE_TREE],
        &["materialize", "garbage", "dest", "--store", STORE],
        &[("tree/a.txt", b"alpha\n")],
        &["dest"],
    ),
];

const GRAMMAR_INPUT: &str = "input.bin";
const GRAMMAR_SCHEMA: &str = "schema.json";
/// The Arrow IPC reference streams of the grammar crate's tests.
const ARROW_MODERN: &[u8] =
    include_bytes!("../../vesper-grammar/tests/fixtures/ipc/modern-v5.arrow");
const ARROW_LEGACY: &[u8] =
    include_bytes!("../../vesper-grammar/tests/fixtures/ipc/legacy-v4.arrow");
const ARROW_SCHEMA_ONLY: &[u8] =
    include_bytes!("../../vesper-grammar/tests/fixtures/ipc/schema-only.arrow");
const ARROW_EMPTY_SCHEMA: &[u8] =
    include_bytes!("../../vesper-grammar/tests/fixtures/ipc/empty-schema.arrow");
const ARROW_SUM_OVERFLOW: &[u8] =
    include_bytes!("../../vesper-grammar/tests/fixtures/ipc/sum-overflow.arrow");
const ARROW_COMPRESSED: &[u8] =
    include_bytes!("../../vesper-grammar/tests/fixtures/ipc/compressed.arrow");
const ARROW_DICTIONARY: &[u8] =
    include_bytes!("../../vesper-grammar/tests/fixtures/ipc/dictionary.arrow");
const ARROW_INT32: &[u8] = include_bytes!("../../vesper-grammar/tests/fixtures/ipc/int32.arrow");
const ARROW_UNSIGNED: &[u8] =
    include_bytes!("../../vesper-grammar/tests/fixtures/ipc/unsigned.arrow");
const ARROW_NESTED: &[u8] = include_bytes!("../../vesper-grammar/tests/fixtures/ipc/nested.arrow");
const ARROW_CUSTOM_METADATA: &[u8] =
    include_bytes!("../../vesper-grammar/tests/fixtures/ipc/custom-metadata.arrow");

/// Two fields: a `u64` and a `string`.
const PB_SCHEMA: &[u8] = br#"{"profile":"vesper.protobuf.explicit-presence/1","root":0,"messages":[{"fields":[{"number":1,"kind":"u64"},{"number":2,"kind":"string"}]}]}"#;
/// One field of every scalar kind, then a string and bytes.
const PB_SCALARS: &[u8] = br#"{"profile":"vesper.protobuf.explicit-presence/1","root":0,"messages":[{"fields":[{"number":1,"kind":"u32"},{"number":2,"kind":"u64"},{"number":3,"kind":"int32"},{"number":4,"kind":"int64"},{"number":5,"kind":"sint32"},{"number":6,"kind":"sint64"},{"number":7,"kind":"bool"},{"number":8,"kind":"fixed32"},{"number":9,"kind":"fixed64"},{"number":10,"kind":"sfixed32"},{"number":11,"kind":"sfixed64"},{"number":12,"kind":"string"},{"number":13,"kind":"bytes"}]}]}"#;
/// A message field naming message 1, and a repeated packed `u32`.
const PB_NESTED: &[u8] = br#"{"profile":"vesper.protobuf.explicit-presence/1","root":0,"messages":[{"fields":[{"number":1,"kind":"message","message":1},{"number":2,"kind":"u32","repeated":true}]},{"fields":[{"number":1,"kind":"string"}]}]}"#;
/// A repeated string.
const PB_REPEATED: &[u8] = br#"{"profile":"vesper.protobuf.explicit-presence/1","root":0,"messages":[{"fields":[{"number":1,"kind":"string","repeated":true}]}]}"#;
/// Twenty `u32` fields, more than a preview shows.
const PB_MANY: &[u8] = br#"{"profile":"vesper.protobuf.explicit-presence/1","root":0,"messages":[{"fields":[{"number":1,"kind":"u32"},{"number":2,"kind":"u32"},{"number":3,"kind":"u32"},{"number":4,"kind":"u32"},{"number":5,"kind":"u32"},{"number":6,"kind":"u32"},{"number":7,"kind":"u32"},{"number":8,"kind":"u32"},{"number":9,"kind":"u32"},{"number":10,"kind":"u32"},{"number":11,"kind":"u32"},{"number":12,"kind":"u32"},{"number":13,"kind":"u32"},{"number":14,"kind":"u32"},{"number":15,"kind":"u32"},{"number":16,"kind":"u32"},{"number":17,"kind":"u32"},{"number":18,"kind":"u32"},{"number":19,"kind":"u32"},{"number":20,"kind":"u32"}]}]}"#;
/// Every scalar of `PB_SCALARS` once.
const PB_SCALARS_INPUT: &[u8] = b"\x08\x2a\x10\x96\x01\x18\xff\xff\xff\xff\xff\xff\xff\xff\xff\x01\x20\xfe\xff\xff\xff\xff\xff\xff\xff\xff\x01\x28\x03\x30\x05\x38\x01\x45\x01\x00\x00\x00\x49\x02\x00\x00\x00\x00\x00\x00\x00\x55\xff\xff\xff\xff\x59\xfe\xff\xff\xff\xff\xff\xff\xff\x62\x02hi\x6a\x03\x01\x02\x03";
/// A nested message with a string, and a packed run of `u32`.
const PB_NESTED_INPUT: &[u8] = b"\x0a\x03abc\x12\x03\x01\x02\x03";
/// Twenty `u32` values.
const PB_MANY_INPUT: &[u8] = b"\x08\x01\x10\x02\x18\x03\x20\x04\x28\x05\x30\x06\x38\x07\x40\x08\x48\x09\x50\x0a\x58\x0b\x60\x0c\x68\x0d\x70\x0e\x78\x0f\x80\x01\x10\x88\x01\x11\x90\x01\x12\x98\x01\x13\xa0\x01\x14";
/// Twenty repeated strings.
const PB_REPEATED_INPUT: &[u8] = b"\x0a\x01a\x0a\x01b\x0a\x01c\x0a\x01d\x0a\x01e\x0a\x01f\x0a\x01g\x0a\x01h\x0a\x01i\x0a\x01j\x0a\x01k\x0a\x01l\x0a\x01m\x0a\x01n\x0a\x01o\x0a\x01p\x0a\x01q\x0a\x01r\x0a\x01s\x0a\x01t";

/// `prefix`, `unit` `count` times, then `suffix`: the bytes of a generated
/// fixture, `N` of them (see [`joined_len`]).
const fn joined<const N: usize>(
    prefix: &[u8],
    unit: &[u8],
    count: usize,
    suffix: &[u8],
) -> [u8; N] {
    let mut bytes = [0; N];
    let mut at = 0;
    let mut i = 0;
    while i < prefix.len() {
        bytes[at] = prefix[i];
        at += 1;
        i += 1;
    }
    let mut repeat = 0;
    while repeat < count {
        let mut i = 0;
        while i < unit.len() {
            bytes[at] = unit[i];
            at += 1;
            i += 1;
        }
        repeat += 1;
    }
    let mut i = 0;
    while i < suffix.len() {
        bytes[at] = suffix[i];
        at += 1;
        i += 1;
    }
    bytes
}

const AUDIT_SNAPSHOT: &str = "snapshot.lock";
const AUDIT_CATALOG: &str = "catalog.json";
const AUDIT_POLICY: &str = "policy.json";
const AUDIT_SOLUTION_JSON: &[u8] = br#"{
  "schema_version": 1,
  "roots": [{"name": "@org/app", "version": "^1", "features": ["native"]}],
  "packages": [
    {
      "manifest": {
        "package": {"name": "@org/app", "version": "1.0.0", "edition": "2026", "license": "MIT"},
        "features": {"native": {"sys_deps": ["libdemo ^1"]}},
        "dependencies": {},
        "build-sandbox": null,
        "resolver": null,
        "verification": null
      },
      "features": []
    }
  ],
  "system_packages": [{"name": "libdemo", "version": "1.0.0"}]
}"#;
const AUDIT_CATALOG_JSON: &[u8] = br#"{
  "schema_version": 1,
  "catalog_id": "example-local-catalog",
  "advisories": [
    {
      "id": "LOCAL-2026-001",
      "package": {"ecosystem": "native", "name": "libdemo"},
      "affected": [{"introduced": "1.0.0", "fixed": "1.1.0", "include_prerelease": true}],
      "severity": "high",
      "summary": "Illustrative local advisory, not a real CVE claim"
    }
  ],
  "native_licenses": [{"name": "libdemo", "version": "1.0.0", "expression": "MIT"}]
}"#;
const AUDIT_POLICY_JSON: &[u8] = br#"{
  "schema_version": 1,
  "minimum_severity": "high",
  "allowed_licenses": ["MIT", "Apache-2.0", "GPL-2.0-only WITH Classpath-exception-2.0"]
}"#;
const AUDIT_CLEAN_CATALOG_JSON: &[u8] = br#"{"schema_version":1,"catalog_id":"empty","advisories":[],"native_licenses":[{"name":"libdemo","version":"1.0.0","expression":"MIT"}]}"#;
const AUDIT_DENY_POLICY_JSON: &[u8] =
    br#"{"schema_version":1,"minimum_severity":"low","allowed_licenses":["Apache-2.0"]}"#;
const AUDIT_UNKNOWN_LICENSE_CATALOG_JSON: &[u8] = br#"{"schema_version":1,"catalog_id":"c","advisories":[],"native_licenses":[{"name":"libdemo","version":"1.0.0","expression":"Not-A-License"}]}"#;
const AUDIT_NO_LICENSE_CATALOG_JSON: &[u8] =
    br#"{"schema_version":1,"catalog_id":"c","advisories":[],"native_licenses":[]}"#;
const AUDIT_PRERELEASE_CATALOG_JSON: &[u8] = br#"{"schema_version":1,"catalog_id":"pre","advisories":[{"id":"A-1","package":{"ecosystem":"vesper","name":"@org/app"},"affected":[{"introduced":"1.0.0-alpha.1+build.5","fixed":null,"include_prerelease":false},{"introduced":"0.1.0","fixed":"1.0.0","include_prerelease":true}],"severity":"critical","summary":"tab\there \"quoted\" \u00e9 \u0001"}],"native_licenses":[{"name":"libdemo","version":"1.0.0","expression":"MIT"}]}"#;
/// A scalar of 2049 bytes (one over the string budget) as a catalog id.
const AUDIT_LONG_ID_CATALOG_JSON: &[u8] = &audit_long_string::<2132>();
const AUDIT_LONG_ID_LEN: usize = 2049;

/// `{"schema_version":1,"catalog_id":"<2049 x>","advisories":[],"native_licenses":[]}`.
const fn audit_long_string<const N: usize>() -> [u8; N] {
    const HEAD: &[u8] = br#"{"schema_version":1,"catalog_id":""#;
    const TAIL: &[u8] = br#"","advisories":[],"native_licenses":[]}"#;
    let mut bytes = [b'x'; N];
    let mut at = 0;
    while at < HEAD.len() {
        bytes[at] = HEAD[at];
        at += 1;
    }
    let mut t = 0;
    while t < TAIL.len() {
        bytes[HEAD.len() + AUDIT_LONG_ID_LEN + t] = TAIL[t];
        t += 1;
    }
    bytes
}

/// The length of [`joined`]'s result.
const fn joined_len(prefix: &[u8], unit: &[u8], count: usize, suffix: &[u8]) -> usize {
    prefix.len() + unit.len() * count + suffix.len()
}

/// `depth` nested empty SEQUENCEs: `N` is twice the depth.
const fn der_nested<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    let mut level = 0;
    while level < N / 2 {
        bytes[2 * level] = 0x30;
        bytes[2 * level + 1] = (2 * (N / 2 - 1 - level)) as u8;
        level += 1;
    }
    bytes
}

/// The Protobuf profile header of a schema file.
const PB_HEADER: &[u8] =
    br#"{"profile":"vesper.protobuf.explicit-presence/1","root":0,"messages":["#;
/// Field 2 holding 240 bytes of `a`.
const PB_LONG_STRING: &[u8] = &joined::<243>(b"\x12\xf0\x01", b"a", 240, b"");
/// A SEQUENCE of twenty NULLs, more children than a preview shows.
const DER_WIDE: &[u8] = &joined::<42>(b"\x30\x28", b"\x05\x00", 20, b"");
/// An OCTET STRING of 40 bytes.
const DER_LONG: &[u8] = &joined::<42>(b"\x04\x28", b"a", 40, b"");
/// Eight and thirty-three nested SEQUENCEs.
const DER_DEEP: &[u8] = &der_nested::<16>();
const DER_TOO_DEEP: &[u8] = &der_nested::<66>();
/// A schema whose only field names its own message.
const PB_CYCLE: &[u8] = br#"{"profile":"vesper.protobuf.explicit-presence/1","root":0,"messages":[{"fields":[{"number":1,"kind":"message","message":0}]}]}"#;
/// One message of 129 fields, and 129 messages.
const PB_WIDE_UNIT: &[u8] = br#"{"number":1,"kind":"u32"},"#;
const PB_WIDE_LAST: &[u8] = br#"{"number":1,"kind":"u32"}]}]}"#;
const PB_WIDE_PREFIX: &[u8] =
    br#"{"profile":"vesper.protobuf.explicit-presence/1","root":0,"messages":[{"fields":["#;
const PB_WIDE_TEXT: &[u8] = &joined::<
    { joined_len(PB_WIDE_PREFIX, PB_WIDE_UNIT, 128, PB_WIDE_LAST) },
>(PB_WIDE_PREFIX, PB_WIDE_UNIT, 128, PB_WIDE_LAST);
const PB_MESSAGES_UNIT: &[u8] = br#"{"fields":[]},"#;
const PB_MESSAGES_LAST: &[u8] = br#"{"fields":[]}]}"#;
const PB_MESSAGES_TEXT: &[u8] = &joined::<
    { joined_len(PB_HEADER, PB_MESSAGES_UNIT, 128, PB_MESSAGES_LAST) },
>(PB_HEADER, PB_MESSAGES_UNIT, 128, PB_MESSAGES_LAST);
/// An Arrow stream with a byte after its end, and one cut short.
const ARROW_TRAILING: &[u8] = &joined::<{ ARROW_MODERN.len() + 1 }>(ARROW_MODERN, b"", 0, b"x");
const ARROW_TRUNCATED: &[u8] = ARROW_MODERN.split_at(ARROW_MODERN.len() - 5).0;

/// A run of the protobuf check over `schema` and `input`.
macro_rules! pb_case {
    ($schema:expr, $input:expr $(,)?) => {
        with_files(
            &[
                "check",
                "protobuf",
                GRAMMAR_INPUT,
                "--schema",
                GRAMMAR_SCHEMA,
                "--json",
            ],
            &[(GRAMMAR_INPUT, $input), (GRAMMAR_SCHEMA, $schema)],
            &[],
        )
    };
}

/// A run of the DER check over `input` with these extra arguments.
macro_rules! der_case {
    ($args:expr, $input:expr $(,)?) => {
        with_files($args, &[(GRAMMAR_INPUT, $input)], &[])
    };
}

const GRAMMAR_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&["check", "--help"]),
    args(&["--json", "-h"]),
    args(&[]),
    args(&["--json"]),
    args(&["bogus"]),
    args(&["check"]),
    args(&["check", "bogus"]),
    args(&["check", "--json"]),
    args(&["check", "der"]),
    args(&["check", "der", "--json"]),
    args(&["check", "der", GRAMMAR_INPUT, "extra"]),
    args(&["check", "der", GRAMMAR_INPUT, "--bogus"]),
    args(&["check", "der", GRAMMAR_INPUT, "--set-of", "--set-of"]),
    args(&["check", "der", GRAMMAR_INPUT, "--schema"]),
    args(&["check", "der", GRAMMAR_INPUT, "--schema", "a", "--schema", "b"]),
    args(&["check", "der", GRAMMAR_INPUT, "--schema", "a"]),
    args(&["check", "der", GRAMMAR_INPUT, "--simd-alignment"]),
    args(&["check", "arrow-ipc", GRAMMAR_INPUT, "--set-of"]),
    args(&["check", "protobuf", GRAMMAR_INPUT]),
    args(&["check", "protobuf", GRAMMAR_INPUT, "--json"]),
    args(&["check", "protobuf", GRAMMAR_INPUT, "--schema", "missing.json", "--json"]),
    args(&["check", "der", "missing.der"]),
    args(&["check", "der", "missing.der", "--json"]),
    args(&["check", "der", "dir", "--json"]),
    with_files(&["check", "der", "dir"], &[("dir/file", b"x")], &[]),
    der_case!(&["check", "der", GRAMMAR_INPUT], b"\x30\x06\x02\x01\x2a\x01\x01\xff"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x30\x06\x02\x01\x2a\x01\x01\xff"),
    der_case!(&["check", "--json", "der", GRAMMAR_INPUT], b"\x30\x00"),
    der_case!(&["check", "der", "--json", GRAMMAR_INPUT], b"\x30\x00"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x0c\x03h\xc3\xa9"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x0c\x02\xc0\x80"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x16\x03abc"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x16\x02\xc3\xa9"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x13\x03A+1"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x13\x01@"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x01\x01\xff"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x01\x01\x00"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x01\x01\x01"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x05\x00"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x06\x03\x2a\x03\x04"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x03\x03\x04\xf0\xf0"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x04\x03abc"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x02\x01\x80"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x02\x08\x7f\xff\xff\xff\xff\xff\xff\xff"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x02\x09\x00\xff\xff\xff\xff\xff\xff\xff\xff"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x02\x08\x80\x00\x00\x00\x00\x00\x00\x00"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x30\x80\x00\x00"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\xa0\x00"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x1f\x81\x00\x00"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x31\x00"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x30\x03\x02\x01"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b""),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x31\x06\x02\x01\x01\x02\x01\x02"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--set-of", "--json"], b"\x31\x06\x02\x01\x01\x02\x01\x02"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--set-of"], b"\x31\x06\x02\x01\x01\x02\x01\x02"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--set-of", "--json"], b"\x31\x06\x02\x01\x02\x02\x01\x01"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--set-of", "--json"], b"\x30\x00"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x02\x02\x00\x2a"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x02\x81\x01\x2a"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x01\x01\x01\x00"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], b"\x02\x01\x2a\x00"),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], DER_WIDE),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], DER_LONG),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], DER_DEEP),
    der_case!(&["check", "der", GRAMMAR_INPUT, "--json"], DER_TOO_DEEP),
    pb_case!(PB_SCHEMA, b"\x08\x2a"),
    pb_case!(PB_SCHEMA, b""),
    pb_case!(PB_SCHEMA, b"\x08\x00"),
    pb_case!(PB_SCHEMA, b"\x08\x2a\x12\x03abc"),
    pb_case!(PB_SCHEMA, b"\x08\xaa\x00"),
    pb_case!(PB_SCHEMA, b"\x08\x01\x08\x02"),
    pb_case!(PB_SCHEMA, b"\x18\x01"),
    pb_case!(PB_SCHEMA, b"\x08\x80"),
    pb_case!(PB_SCHEMA, b"\x12\x02\xc0\x80"),
    pb_case!(PB_SCHEMA, b"\x12\x05abc"),
    pb_case!(PB_SCHEMA, b"\x10\x01"),
    pb_case!(PB_SCHEMA, b"\x12\x03\xc3\xa9\xe2"),
    pb_case!(PB_SCHEMA, b"\x12\x01a\x08\x01"),
    pb_case!(PB_SCHEMA, b"\x00\x01"),
    pb_case!(PB_SCHEMA, b"\x08\x96\x01"),
    pb_case!(PB_SCHEMA, b"\x08\x80\x80\x80\x80\x80\x80\x80\x80\x80\x80\x01"),
    pb_case!(PB_SCALARS, PB_SCALARS_INPUT),
    pb_case!(PB_NESTED, PB_NESTED_INPUT),
    pb_case!(PB_NESTED, b"\x12\x00"),
    pb_case!(PB_NESTED, b"\x0a\x00"),
    pb_case!(PB_NESTED, b"\x0a\x05abc"),
    pb_case!(PB_NESTED, b"\x12\x03\x01\x02\x03\x12\x01\x04"),
    pb_case!(PB_NESTED, b"\x10\x01\x10\x02"),
    pb_case!(PB_REPEATED, PB_REPEATED_INPUT),
    pb_case!(PB_REPEATED, b"\x0a\x01a\x12\x01b"),
    pb_case!(PB_REPEATED, b"\x0a\x01b\x0a\x01a"),
    pb_case!(PB_MANY, PB_MANY_INPUT),
    pb_case!(PB_SCHEMA, PB_LONG_STRING),
    with_files(
        &["check", "protobuf", GRAMMAR_INPUT, "--schema", GRAMMAR_SCHEMA],
        &[(GRAMMAR_INPUT, b"\x08\x2a"), (GRAMMAR_SCHEMA, PB_SCHEMA)],
        &[],
    ),
    with_files(
        &["--schema", GRAMMAR_SCHEMA, "check", "protobuf", GRAMMAR_INPUT],
        &[(GRAMMAR_INPUT, b"\x08\x2a"), (GRAMMAR_SCHEMA, PB_SCHEMA)],
        &[],
    ),
    with_files(
        &["check", "protobuf", GRAMMAR_INPUT, "--schema", "dir", "--json"],
        &[(GRAMMAR_INPUT, b"\x08\x2a"), ("dir/file", b"x")],
        &[],
    ),
    with_files(
        &["check", "protobuf", GRAMMAR_INPUT, "--schema", "missing.json", "--json"],
        &[(GRAMMAR_INPUT, b"\x08\x2a")],
        &[],
    ),
    pb_case!(b"", b"\x08\x2a"),
    pb_case!(b"{", b"\x08\x2a"),
    pb_case!(b"[]", b"\x08\x2a"),
    pb_case!(b"null", b"\x08\x2a"),
    pb_case!(b"1", b"\x08\x2a"),
    pb_case!(b"1.5", b"\x08\x2a"),
    pb_case!(b"\"x\"", b"\x08\x2a"),
    pb_case!(b"true", b"\x08\x2a"),
    pb_case!(b"{}", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"x\"}", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\"}", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0}", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"x\",\"root\":0,\"messages\":[]}", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[]}", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":1,\"messages\":[{\"fields\":[]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[]}],\"extra\":1}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[],\"extra\":1}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\",\"extra\":true}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u65\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":7}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":null}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":\"1\",\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":-1,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":4294967296,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1.5,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\",\"repeated\":1}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\",\"repeated\":null}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\",\"message\":null}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\",\"message\":0}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"message\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"message\",\"message\":5}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"message\",\"message\":0}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":0,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":19500,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":2,\"kind\":\"u64\"},{\"number\":1,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\"},{\"number\":1,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":1,\"root\":0,\"messages\":[]}", b""),
    pb_case!(b"{\"profile\":null,\"root\":0,\"messages\":[]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":\"0\",\"messages\":[]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":-1,\"messages\":[]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":{}}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":1}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[1]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":1}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[1]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[\"x\"]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[null]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[true]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[null]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[\"a\\\"b\\n\"]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[],\"\\u0078\":1}", b""),
    pb_case!(b"{\n  \"profile\":\"vesper.protobuf.explicit-presence/1\",\n  \"root\":0,\n  \"messages\":[ {\n \"fields\":[]\n, \"extra\" : 1 } ]\n}\n", b""),
    pb_case!(b"{\n  \"profile\":\"vesper.protobuf.explicit-presence/1\",\n  \"root\":0\n}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"root\":0,\"messages\":[]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"r\\u006fot\":0,\"root\":0,\"messages\":[]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"\\u006eumber\":1,\"kind\":\"u64\"}]}]}", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\",\"message\":null}]}]}", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"wrong\",\"root\":0,\"messages\":[],\"unknown\":[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[0]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]}", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\"}]}]}\n", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\"}]}]} x", b"\x08\x2a"),
    pb_case!(b"\xff", b"\x08\x2a"),
    pb_case!(&[b' '; 65537], b"\x08\x2a"),
    pb_case!(&[b' '; 65536], b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":-0,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1e2,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1E2,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1.0,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":2.50,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1.5e300,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":0.5,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":-1.5,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":4294967295,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":18446744073709551615,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":18446744073709551616,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":-9223372036854775808,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":-9223372036854775809,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1e400,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":12345678901234567890123,\"kind\":\"u64\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":-0,\"messages\":[{\"fields\":[]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":1.5,\"messages\":[{\"fields\":[]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":18446744073709551615,\"messages\":[{\"fields\":[]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":18446744073709551616,\"messages\":[{\"fields\":[]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":-1,\"messages\":[{\"fields\":[]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":1e2,\"messages\":[{\"fields\":[]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"message\",\"message\":-0}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"message\",\"message\":1.5}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"message\",\"message\":18446744073709551615}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"message\",\"message\":18446744073709551616}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"message\",\"message\":-1}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u\\u0033\\u0032\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"\\u00e9\\n\\u0001\\t\\\\\\\"\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"\xc3\x83\xc2\xa9\\ud83d\\ude00\"}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\",\"\\u00e9x\\\"y\":1}]}]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\",\"\xc3\x83\xc2\xa9\":1}]}]}", b""),
    pb_case!(b"{\"profile\":\"a\\nb\xc3\x83\xc2\xa9\\u0001\",\"root\":\"\xc3\x83\xc2\xa9\\n\",\"messages\":[]}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":\"x\\u0000y\\u007f\",\"messages\":[]}", b""),
    pb_case!(b"{\"profile\":[1],\"root\":0,\"messages\":[]}", b""),
    pb_case!(b"{\"profile\":{},\"root\":0,\"messages\":[]}", b""),
    pb_case!(b"{\"profile\":true,\"root\":0,\"messages\":[]}", b""),
    pb_case!(b"{\"profile\":false,\"root\":0,\"messages\":[]}", b""),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[{\"fields\":[[1,\"u64\"]]}]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[[[1,\"u64\"],[2,\"string\",false]]]]]", b"\x08\x2a"),
    pb_case!(b"[\"x\"]", b"\x08\x2a"),
    pb_case!(b"[\"x\",0]", b"\x08\x2a"),
    pb_case!(b"[1]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[],1]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[{\"fields\":[]},[]]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[]]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[[]]]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[[[]]]]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[[[1]]]]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[[[1,\"u64\",true,null,9]]]]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[[[1,\"u64\",true,null]]]]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[[[1,\"message\",false,0]]]]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[[[1,\"u64\",false,0]]]]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[[[1,\"u64\",1]]]]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[[[1,\"u64\",false,0,\"x\"],[2,\"u64\"]]]]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[{\"fields\":[],\"x\":1}]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[[[],1]]]", b"\x08\x2a"),
    pb_case!(b"[1,0,[]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",\"0\",[]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,1]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,{}]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[1]]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[true]]", b"\x08\x2a"),
    pb_case!(b"[\n  \"vesper.protobuf.explicit-presence/1\",\n  0\n]", b"\x08\x2a"),
    pb_case!(b"[\"vesper.protobuf.explicit-presence/1\",0,[\n [ [\n [1,\n\"u64\"\n,false,\n\n 1,\n 2] ] ]\n]]", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\"\n,\"root\":0,\"messages\":[],\"extra\"\n\t\r :\n1}", b""),
    pb_case!(b"{\r\n\t\"profile\":\"vesper.protobuf.explicit-presence/1\",\r\n\t\"root\":0\r\n}", b""),
    pb_case!(b"{\"profile\":\"vesper.protobuf.explicit-presence/1\",\"root\":0,\"messages\":[{\"fields\":[{\"number\":1,\"kind\":\"u64\"\n   \n   }]\n\n}]\n\n\n}", b"\x08\x2a"),
    pb_case!(b"{\"profile\":\"\xc3\x83\xc2\xa9\xc3\x83\xc2\xa9\",\"root\":0\n}", b""),
    pb_case!(b"  {  \"profile\" : \"vesper.protobuf.explicit-presence/1\" , \"root\" : 0 , \"messages\" : [ { \"fields\" : [ { \"number\" : 1 , \"kind\" : \"u64\" , \"repeated\" : false } ] } ] }  \n", b"\x08\x2a"),
    pb_case!(b"{\"messages\":[{\"fields\":[{\"repeated\":true,\"kind\":\"u64\",\"number\":1}]}],\"root\":0,\"profile\":\"vesper.protobuf.explicit-presence/1\"}", b"\x0a\x01\x2a"),
    pb_case!(b"{\"messages\":[{\"fields\":[{\"repeated\":true,\"kind\":\"u64\",\"number\":1}]}],\"root\":0,\"profile\":\"vesper.protobuf.explicit-presence/1\"}", b"\x08\x2a\x08\x2b"),
    pb_case!(b"{\"messages\":[{\"fields\":[{\"repeated\":true,\"kind\":\"u64\",\"number\":1}]}],\"root\":0,\"profile\":\"vesper.protobuf.explicit-presence/1\"}", b"\x0a\x03\x2a\x2b\x2c"),
    pb_case!(PB_CYCLE, b""),
    pb_case!(PB_WIDE_TEXT, b""),
    pb_case!(PB_MESSAGES_TEXT, b""),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_MODERN)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT],
        &[(GRAMMAR_INPUT, ARROW_MODERN)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_LEGACY)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--simd-alignment", "--json"],
        &[(GRAMMAR_INPUT, ARROW_MODERN)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--simd-alignment", "--json"],
        &[(GRAMMAR_INPUT, ARROW_LEGACY)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_SCHEMA_ONLY)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_EMPTY_SCHEMA)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_SUM_OVERFLOW)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_COMPRESSED)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_DICTIONARY)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_INT32)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_UNSIGNED)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_NESTED)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_CUSTOM_METADATA)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, b"not an Arrow stream")],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, b"")],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_TRAILING)],
        &[],
    ),
    with_files(
        &["check", "arrow-ipc", GRAMMAR_INPUT, "--json"],
        &[(GRAMMAR_INPUT, ARROW_TRUNCATED)],
        &[],
    ),
];

/// A run of `args` over the snapshot, catalog and policy given.
macro_rules! audit_case {
    ($args:expr, $snapshot:expr, $catalog:expr, $policy:expr $(,)?) => {
        with_files(
            $args,
            &[
                (AUDIT_SNAPSHOT, $snapshot),
                (AUDIT_CATALOG, $catalog),
                (AUDIT_POLICY, $policy),
            ],
            &[],
        )
    };
}

/// Catalogs whose reading or validation fails, each audited with the
/// example snapshot and policy.
const AUDIT_CATALOG_ERRORS: &[&[u8]] = &[
    br#"{"schema_version":1,"catalog_id":"c","advisories":[],"native_licenses":[],"x":1}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[]}"#,
    br#"{"schema_version":"1","catalog_id":"c","advisories":[],"native_licenses":[]}"#,
    br#"{"schema_version":-1,"catalog_id":"c","advisories":[],"native_licenses":[]}"#,
    br#"{"schema_version":4294967296,"catalog_id":"c","advisories":[],"native_licenses":[]}"#,
    br#"{"schema_version":1.5,"catalog_id":"c","advisories":[],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":1,"advisories":[],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":{},"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[1],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"x","name":"n"},"affected":[],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"name":"n"},"affected":[],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"vesper","name":"bad"},"affected":[],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"vesper"},"affected":[],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n","extra":1},"affected":[],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n"},"affected":[],"severity":"bogus","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n"},"affected":[],"severity":3,"summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n"},"affected":[],"severity":{"high":1},"summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n"},"affected":[],"severity":{},"summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n"},"affected":[],"severity":["high"],"summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n"},"affected":[{"introduced":"1.0","fixed":null,"include_prerelease":false}],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n"},"affected":[{"introduced":"1.0.0","include_prerelease":false}],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n"},"affected":[{"introduced":1,"fixed":null,"include_prerelease":false}],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n"},"affected":[{"introduced":"1.0.0","fixed":null,"include_prerelease":0}],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n"},"affected":[{"introduced":"01.0.0","fixed":null,"include_prerelease":false}],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":"native","name":"n"},"affected":[{"introduced":"","fixed":null,"include_prerelease":false}],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[],"native_licenses":[{"name":"n","version":"1.0.0"}]}"#,
    br#"[1,"c",[],[]]"#,
    br#"[1,"c",[],[],5]"#,
    br#"["c"]"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":["native","n"],"affected":[],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":[],"affected":[],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":["native"],"affected":[],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":["native","n","m"],"affected":[],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":"native","affected":[],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[{"id":"a","package":{"ecosystem":1,"name":"n"},"affected":[],"severity":"low","summary":"s"}],"native_licenses":[]}"#,
    br#"{"x":1,"catalog_id":2}"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[],"native_licenses":[]} x"#,
    br#"{"schema_version":1,"catalog_id":"c","advisories":[],"native_licenses":[],}"#,
    br#"{"schema_version":1,"schema_version":2}"#,
    br#"{"a":{"b":1,"b":2}}"#,
    br#"null"#,
    br#""x""#,
    br#"12"#,
    br#"-"#,
    br#"tru"#,
    br#"[1,,2]"#,
    br#"{"a" 1}"#,
    br#"{1:2}"#,
    br#""#,
    br#"   
"#,
    b"\xef\xbb\xbf{}",
    br#"{"#,
    br#"{"a""#,
    br#"{"a":"#,
    br#"[1"#,
    br#"[1,"#,
    br#"{"schema_version":1,"catalog_id":"\q"}"#,
    br#"{"schema_version":1,"catalog_id":"\ud800"}"#,
    br#"{"schema_version":1,"catalog_id":"\u12"}"#,
    b"{\x22schema_version\x22:1,\x22catalog_id\x22:\x22a\x09b\x22}",
    br#"{"schema_version":01}"#,
    br#"{"schema_version":1e999}"#,
    br#"{"schema_version":-0}"#,
    br#"{"schema_version":1.0}"#,
    br#"{"schema_version":18446744073709551616}"#,
    br#"{"schema_version":nulx}"#,
    br#"{
  "schema_version": 1,
  "catalog_id": [
 1,
 2 x]}"#,
    br#"{
  "a": 1,
  "a" :
 2}"#,
];

/// Policies whose reading or validation fails (or that change the result).
const AUDIT_POLICY_ERRORS: &[&[u8]] = &[
    br#"{"schema_version":1,"minimum_severity":"low"}"#,
    br#"{"schema_version":1,"minimum_severity":"low","allowed_licenses":[]}"#,
    br#"{"schema_version":1,"minimum_severity":"low","allowed_licenses":["MIT","MIT"]}"#,
    br#"{"schema_version":2,"minimum_severity":"low","allowed_licenses":["MIT"]}"#,
    br#"{"schema_version":1,"minimum_severity":"High","allowed_licenses":["MIT"]}"#,
    br#"{"schema_version":1,"minimum_severity":"low","allowed_licenses":["Weird-1.0"]}"#,
    br#"{"schema_version":1,"minimum_severity":"low","allowed_licenses":["MIT OR Apache-2.0"]}"#,
    br#"{"schema_version":1,"minimum_severity":"low","allowed_licenses":[1]}"#,
    br#"{"schema_version":1,"minimum_severity":"low","allowed_licenses":["MIT"],"x":1}"#,
    br#"[1,"low",["MIT"]]"#,
    br#"[1,"low"]"#,
    br#"{"schema_version":1,"minimum_severity":{"high":null},"allowed_licenses":["MIT"]}"#,
];

/// Snapshots whose reading or validation fails.
const AUDIT_SNAPSHOT_ERRORS: &[&[u8]] = &[
    br#""#,
    br#"{}"#,
    br#"{"schema_version":1,"roots":[],"packages":[],"system_packages":[],"zz":1}"#,
    br#"{"schema_version":1}"#,
    br#"{"schema_version":"a"}"#,
    br#"{"schema_version":1,"schema_version":1}"#,
    br#"{"schema_version":1,"roots":[],"packages":[],"system_packages":[]}"#,
    br#"{"schema_version":1,"roots":[{"name":"x","version":"^1","features":[]}],"packages":[],"system_packages":[]}"#,
    br#"{"schema_version":1,"roots":[{"name":"@a/b","version":"^x","features":[]}],"packages":[],"system_packages":[]}"#,
    br#"{"system_packages":[],"packages":[],"roots":[{"name":"@a/b","version":"^1","features":[]}],"schema_version":1}"#,
    br#"[1,[],[],[]]"#,
    br#"[1,[],[]]"#,
];

const AUDIT_ARGS: &[&str] = &[
    AUDIT_SNAPSHOT,
    "--catalog",
    AUDIT_CATALOG,
    "--policy",
    AUDIT_POLICY,
];

const AUDIT_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&["--bogus", "--help"]),
    args(&["--help", "--bogus"]),
    args(&["--catalog"]),
    args(&["--policy"]),
    args(&["--catalog", "a", "--catalog", "b"]),
    args(&["--policy", "a", "--policy", "b"]),
    args(&["--bogus"]),
    args(&["-"]),
    args(&["a", "b"]),
    args(&[]),
    args(&["--json"]),
    args(&["--catalog", "c.json"]),
    args(&["--policy", "p.json"]),
    args(&["s.lock", "--catalog", "c.json", "--policy", "p.json"]),
    args(&["--catalog", "c.json", "--policy", "p.json"]),
    args(&["--catalog", "q\"c", "--policy", "p.json", "--json"]),
    with_files(
        &["--catalog", "dir", "--policy", "dir"],
        &[("dir/f", b"1")],
        &[],
    ),
    // The shipped example: a finding for the native library, and its
    // variants.
    audit_case!(
        AUDIT_ARGS,
        AUDIT_SOLUTION_JSON,
        AUDIT_CATALOG_JSON,
        AUDIT_POLICY_JSON
    ),
    audit_case!(
        &[
            AUDIT_SNAPSHOT,
            "--json",
            "--catalog",
            AUDIT_CATALOG,
            "--policy",
            AUDIT_POLICY
        ],
        AUDIT_SOLUTION_JSON,
        AUDIT_CATALOG_JSON,
        AUDIT_POLICY_JSON,
    ),
    audit_case!(
        AUDIT_ARGS,
        AUDIT_SOLUTION_JSON,
        AUDIT_CLEAN_CATALOG_JSON,
        AUDIT_POLICY_JSON
    ),
    audit_case!(
        AUDIT_ARGS,
        AUDIT_SOLUTION_JSON,
        AUDIT_CLEAN_CATALOG_JSON,
        AUDIT_DENY_POLICY_JSON
    ),
    audit_case!(
        AUDIT_ARGS,
        AUDIT_SOLUTION_JSON,
        AUDIT_UNKNOWN_LICENSE_CATALOG_JSON,
        AUDIT_POLICY_JSON,
    ),
    audit_case!(
        AUDIT_ARGS,
        AUDIT_SOLUTION_JSON,
        AUDIT_NO_LICENSE_CATALOG_JSON,
        AUDIT_POLICY_JSON
    ),
    audit_case!(
        AUDIT_ARGS,
        AUDIT_SOLUTION_JSON,
        AUDIT_PRERELEASE_CATALOG_JSON,
        AUDIT_POLICY_JSON
    ),
    audit_case!(
        AUDIT_ARGS,
        AUDIT_SOLUTION_JSON,
        AUDIT_LONG_ID_CATALOG_JSON,
        AUDIT_POLICY_JSON
    ),
];

const APP_LOCK: &[u8] = lock!("[]", "1.2.0");
const OLD_MATH_LOCK: &[u8] = lock!("[]", "1.0.0");
const FEATURE_LOCK: &[u8] = lock!(r#"["extra"]"#, "1.2.0");
const OTHER_ROOT_LOCK: &[u8] = br#"{"schema_version":1,"roots":[{"name":"@test/other","version":"=1.0.0","features":[]}],"packages":[]}"#;
const NO_ROOTS_LOCK: &[u8] = br#"{"schema_version":1,"roots":[],"packages":[]}"#;
const DANGLING_ROOT_LOCK: &[u8] =
    br#"{"schema_version":1,"roots":[{"name":"@test/app","version":"=1.0.0"}],"packages":[]}"#;
const WRONG_VERSION_LOCK: &[u8] = lock!("[]", "1.2.0");
const UNKNOWN_FIELD_LOCK: &[u8] = br#"{"schema_version":1,"roots":[],"packages":[],"x":1}"#;
/// The application with `Fs` allowed, over `@test/math` 1.0.0 without it.
const FS_BASELINE: &[u8] = br#"{"schema_version":1,"roots":[{"name":"@test/app","version":"=1.0.0","features":[]}],"packages":[{"manifest":{"package":{"name":"@test/app","version":"1.0.0","edition":"2026","license":null,"capability_ceiling":["Fs"],"forbid_unsafe_ffi":true},"features":{"extra":{"enables_effects":[],"deps":[],"features":[],"sys_deps":[]}},"dependencies":{"@test/math":{"version":"^1","effects":["Fs"],"optional":false,"features":[]}},"build-sandbox":null,"resolver":null,"verification":null},"features":[]},{"manifest":{"package":{"name":"@test/math","version":"1.0.0","edition":"2026","license":null,"capability_ceiling":[],"forbid_unsafe_ffi":true},"features":{},"dependencies":{},"build-sandbox":null,"resolver":null,"verification":null},"features":[]}],"system_packages":[]}"#;

/// `vesper resolve` over the files of a case, where the first arguments are
/// the manifest and the catalog (and so on); it reads back what it writes.
macro_rules! resolve_case {
    ($args:expr, $files:expr $(,)?) => {
        with_files($args, $files, &[LOOM_LOCK])
    };
}

const RESOLVE_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&["--catalog", "x", "--help", "--bogus"]),
    args(&["--bogus", "--help"]),
    args(&[]),
    args(&["--bogus"]),
    args(&["-"]),
    args(&["--catalog"]),
    args(&["-o"]),
    args(&["--features"]),
    args(&["--max-decisions"]),
    args(&["--max-decisions", "0"]),
    args(&["--max-decisions", "x"]),
    args(&["--max-decisions", "-1"]),
    args(&["--max-decisions", "+"]),
    args(&["--max-decisions", "18446744073709551616"]),
    args(&["--baseline"]),
    args(&["--lockfile"]),
    args(&["--catalog", "c", "--features", "a,,b"]),
    args(&["--catalog", "c", "--features", ""]),
    args(&["--catalog", "c", "--features", "a,"]),
    args(&["a", "b"]),
    args(&["--lockfile", "x"]),
    args(&["--locked", "-o", "x"]),
    args(&["--locked", "--max-decisions", "3"]),
    args(&["--locked", "--baseline", "x"]),
    args(&["--baseline", "a", "--baseline", "b"]),
    args(&["--lockfile", "a", "--lockfile", "b", "--locked"]),
    args(&["--catalog", "missing.json"]),
    with_files(
        &["--catalog", CATALOG_JSON],
        &[(CATALOG_JSON, MATH_CATALOG)],
        &[],
    ),
    with_files(&["missing.toml", "--catalog", CATALOG_JSON], &[(CATALOG_JSON, MATH_CATALOG)], &[]),
    with_files(
        &["dir", "--catalog", CATALOG_JSON],
        &[(CATALOG_JSON, MATH_CATALOG), ("dir/file", b"x")],
        &[],
    ),
    with_files(
        &[LOOM_TOML, "--catalog", "missing.json", "--json"],
        &[(LOOM_TOML, APP_MANIFEST)],
        &[],
    ),
    with_files(
        &[LOOM_TOML, "--catalog", "dir"],
        &[(LOOM_TOML, APP_MANIFEST), ("dir/file", b"x")],
        &[],
    ),
    // A fresh resolution.
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "-o", LOOM_LOCK],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "-o", LOOM_LOCK, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--features", "extra", "-o", LOOM_LOCK],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--features", "nofeature"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--features", "nofeature", "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--max-decisions", "+5", "--catalog", CATALOG_JSON, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--max-decisions", "1"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    // The manifest and the written file are named by path; the staging file
    // of a failed write carries the process id, so no such run is compared.
    with_files(
        &["app.toml", "--catalog", CATALOG_JSON, "-o", "sub/out.lock"],
        &[("app.toml", APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), ("sub/keep", b"")],
        &["sub/out.lock"],
    ),
    resolve_case!(
        &["--catalog", "a.json", "--catalog", CATALOG_JSON, "-o", "x", "-o", LOOM_LOCK],
        &[
            (LOOM_TOML, APP_MANIFEST),
            ("a.json", b"not json"),
            (CATALOG_JSON, MATH_CATALOG)
        ],
    ),
    // Every table of a manifest, native packages and features.
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, BIG_MANIFEST), (CATALOG_JSON, BIG_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--features", "extra", "-o", LOOM_LOCK, "--json"],
        &[(LOOM_TOML, BIG_MANIFEST), (CATALOG_JSON, BIG_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--features", "more,extra,more", "-o", LOOM_LOCK],
        &[(LOOM_TOML, BIG_MANIFEST), (CATALOG_JSON, BIG_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--features", "extra", "--max-decisions", "1"],
        &[(LOOM_TOML, BIG_MANIFEST), (CATALOG_JSON, BIG_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--features", "extra", "--max-decisions", "2", "--json"],
        &[(LOOM_TOML, BIG_MANIFEST), (CATALOG_JSON, BIG_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, POLICY_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--json"],
        &[(LOOM_TOML, BIG_MANIFEST), (CATALOG_JSON, POLICY_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, UNSAT_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--json"],
        &[(LOOM_TOML, UNSAT_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, CONFLICT_MANIFEST), (CATALOG_JSON, CONFLICT_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--json"],
        &[(LOOM_TOML, CONFLICT_MANIFEST), (CATALOG_JSON, CONFLICT_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--max-decisions", "3", "--json"],
        &[(LOOM_TOML, CONFLICT_MANIFEST), (CATALOG_JSON, CONFLICT_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, SYSTEM_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, DUPLICATE_SYSTEM_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, EMPTY_SYSTEM_NAME_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, ROOT_TWICE_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, SCHEMA_TWO_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, DUPLICATE_CANDIDATE_CATALOG)],
    ),
    // The manifest and catalog serde and TOML reject.
    bad_catalog!(b""),
    bad_catalog!(b"{\"schema_version\":1,"),
    bad_catalog!(b"[]"),
    bad_catalog!(b"{\"packages\":[]}"),
    bad_catalog!(br#"{"schema_version":1,"packages":[],"extra":1}"#),
    bad_catalog!(br#"{"schema_version":"1","packages":[]}"#),
    bad_catalog!(br#"{"schema_version":1,"packages":{}}"#),
    bad_catalog!(br#"{"schema_version":1,"packages":[{"package":{"name":"bad","version":"1.0.0","edition":"2026"}}]}"#),
    bad_catalog!(br#"{"schema_version":1,"packages":[{"package":{"name":"@t/a","version":"1.0","edition":"2026"}}]}"#),
    bad_catalog!(br#"{"schema_version":1,"packages":[1]}"#),
    bad_catalog!(br#"{"schema_version":1,"packages":[]} x"#),
    bad_catalog!(br#"{"schema_version":4294967296,"packages":[]}"#),
    bad_catalog!(b"

  {\"schema_version\":1,
 \"packages\":[nul]}"),
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, SYNTAX_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, UNKNOWN_FIELD_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, BAD_NAME_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, BAD_VERSION_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--json"],
        &[(LOOM_TOML, INVALID_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, b""), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON],
        &[(LOOM_TOML, NON_UTF8_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    // Locked validation.
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (LOOM_LOCK, APP_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked", "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (LOOM_LOCK, APP_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked", "--lockfile", OLD_LOCK, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, OLD_MATH_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked", "--lockfile", OLD_LOCK],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, FEATURE_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked", "--lockfile", OLD_LOCK, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, FEATURE_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked", "--lockfile", OLD_LOCK, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, LOW_CATALOG), (OLD_LOCK, WRONG_VERSION_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked", "--lockfile", OLD_LOCK, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, NO_ROOTS_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked", "--lockfile", OLD_LOCK],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, DANGLING_ROOT_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked", "--lockfile", OLD_LOCK, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, OTHER_ROOT_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked", "--lockfile", OLD_LOCK],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, UNKNOWN_FIELD_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked", "--lockfile", OLD_LOCK],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, b"")],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked", "--lockfile", OLD_LOCK],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, b"[]")],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--locked"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--features", "extra", "--locked", "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (LOOM_LOCK, FEATURE_LOCK)],
    ),
    // The upgrade guard.
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK],
        &[(LOOM_TOML, FS_MANIFEST), (CATALOG_JSON, LOW_CATALOG), (OLD_LOCK, FS_BASELINE)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK, "-o", LOOM_LOCK, "--json"],
        &[(LOOM_TOML, FS_MANIFEST), (CATALOG_JSON, LOW_CATALOG), (OLD_LOCK, FS_BASELINE)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK],
        &[(LOOM_TOML, FS_MANIFEST), (CATALOG_JSON, HIGH_CATALOG), (OLD_LOCK, FS_BASELINE)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK, "--json"],
        &[(LOOM_TOML, FS_MANIFEST), (CATALOG_JSON, HIGH_CATALOG), (OLD_LOCK, FS_BASELINE)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK, "-o", LOOM_LOCK],
        &[(LOOM_TOML, FS_MANIFEST), (CATALOG_JSON, FFI_CATALOG), (OLD_LOCK, FS_BASELINE)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK, "--json"],
        &[(LOOM_TOML, FS_MANIFEST), (CATALOG_JSON, FFI_CATALOG), (OLD_LOCK, FS_BASELINE)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, APP_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, OTHER_ROOT_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, b"")],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, NO_ROOTS_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK, "--json"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, DANGLING_ROOT_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", OLD_LOCK],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG), (OLD_LOCK, UNKNOWN_FIELD_LOCK)],
    ),
    resolve_case!(
        &["--catalog", CATALOG_JSON, "--baseline", "missing.lock"],
        &[(LOOM_TOML, APP_MANIFEST), (CATALOG_JSON, MATH_CATALOG)],
    ),
];

/// The signed fixture of the attest tool: an identity, a policy of two
/// operators, their bundle and the artifact it signs (the files of
/// packages/vesper-loom-trust/tests/fixtures), and variants that each break one
/// thing. Most run at `--at 150`, inside the policy and statement windows;
/// the `import` cases also read back the store.
const ATTEST_FILES: &[(&str, &[u8])] = &[
    (
        "identity.json",
        include_bytes!("fixtures/attest/identity.json"),
    ),
    ("policy.json", include_bytes!("fixtures/attest/policy.json")),
    ("bundle.json", include_bytes!("fixtures/attest/bundle.json")),
    (
        "artifact.bin",
        include_bytes!("fixtures/attest/artifact.bin"),
    ),
    (
        "identity-tree.json",
        include_bytes!("fixtures/attest/identity-tree.json"),
    ),
    (
        "identity-other.json",
        include_bytes!("fixtures/attest/identity-other.json"),
    ),
    (
        "policy-three.json",
        include_bytes!("fixtures/attest/policy-three.json"),
    ),
    (
        "policy-revoked.json",
        include_bytes!("fixtures/attest/policy-revoked.json"),
    ),
    (
        "bundle-tampered.json",
        include_bytes!("fixtures/attest/bundle-tampered.json"),
    ),
    ("other.bin", b"not the signed bytes"),
    ("empty.json", b""),
    ("brace.json", b"{"),
    ("array.json", b"[]"),
    ("extra.json", b"{\"package\":1}"),
];

/// A `verify` of the named identity, policy, bundle and artifact (and any
/// further arguments) over [`ATTEST_FILES`].
macro_rules! signed {
    ($expected:expr, $policy:expr, $bundle:expr, $artifact:expr $(, $more:expr)*) => {
        with_files(
            &[
                "verify",
                "--expected",
                $expected,
                "--policy",
                $policy,
                "--bundle",
                $bundle,
                "--artifact",
                $artifact,
                $($more,)*
            ],
            ATTEST_FILES,
            &[],
        )
    };
}

/// Where `import` puts the signed blob, and the layout marker.
const ATTEST_OBJECT: &str = "store/objects/v1/artifact/blob/8d/8dcf0460049a0a16a51cafcf33facd9d53d4ac90744a780f641937b55f8036f3";
const ATTEST_LAYOUT: &str = "store/LAYOUT";

const ATTEST_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&[]),
    args(&["bogus"]),
    args(&["verify"]),
    args(&["verify", "--expected"]),
    args(&[
        "verify",
        "--expected",
        "identity.json",
        "--expected",
        "identity.json",
    ]),
    args(&["verify", "--bogus"]),
    args(&["verify", "--store", "store"]),
    args(&["import"]),
    args(&[
        "import",
        "--expected",
        "identity.json",
        "--policy",
        "policy.json",
        "--bundle",
        "bundle.json",
        "--artifact",
        "artifact.bin",
    ]),
    args(&["import", "--store"]),
    args(&["verify", "--at"]),
    args(&["verify", "--at", "1", "--at", "2"]),
    args(&["verify", "--at", "-1"]),
    args(&["verify", "--at", "+5"]),
    args(&["verify", "--at", "18446744073709551616"]),
    args(&["verify", "--at", "x"]),
    signed!(
        "identity.json",
        "policy.json",
        "bundle.json",
        "artifact.bin"
    ),
    signed!(
        "identity.json",
        "policy.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "150"
    ),
    signed!(
        "identity.json",
        "policy.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "150",
        "--json"
    ),
    with_files(
        &[
            "verify",
            "--json",
            "--artifact",
            "artifact.bin",
            "--bundle",
            "bundle.json",
            "--policy",
            "policy.json",
            "--expected",
            "identity.json",
            "--at",
            "0150",
        ],
        ATTEST_FILES,
        &[],
    ),
    signed!(
        "identity.json",
        "policy.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "5"
    ),
    signed!(
        "identity.json",
        "policy.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "2000",
        "--json"
    ),
    signed!(
        "identity.json",
        "policy.json",
        "bundle.json",
        "other.bin",
        "--at",
        "150"
    ),
    signed!(
        "identity.json",
        "policy.json",
        "bundle.json",
        "other.bin",
        "--at",
        "150",
        "--json"
    ),
    signed!(
        "identity.json",
        "policy-three.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "150",
        "--json"
    ),
    signed!(
        "identity.json",
        "policy-revoked.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "150"
    ),
    signed!(
        "identity.json",
        "policy.json",
        "bundle-tampered.json",
        "artifact.bin",
        "--at",
        "150",
        "--json"
    ),
    signed!(
        "identity-other.json",
        "policy.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "150",
        "--json"
    ),
    signed!(
        "identity-tree.json",
        "policy.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "150"
    ),
    signed!(
        "identity-tree.json",
        "policy.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "150",
        "--json"
    ),
    signed!(
        "identity.json",
        "policy.json",
        "bundle.json",
        "missing.bin",
        "--at",
        "150"
    ),
    signed!(
        "missing.json",
        "policy.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "150"
    ),
    signed!(
        "empty.json",
        "policy.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "150"
    ),
    signed!(
        "identity.json",
        "brace.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "150"
    ),
    signed!(
        "identity.json",
        "policy.json",
        "array.json",
        "artifact.bin",
        "--at",
        "150"
    ),
    signed!(
        "extra.json",
        "policy.json",
        "bundle.json",
        "artifact.bin",
        "--at",
        "150"
    ),
    signed!(
        "identity.json",
        "policy.json",
        "bundle.json",
        ".",
        "--at",
        "150"
    ),
    with_files(
        &[
            "import",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--artifact",
            "artifact.bin",
            "--store",
            "store",
            "--at",
            "150",
        ],
        ATTEST_FILES,
        &[ATTEST_OBJECT, ATTEST_LAYOUT],
    ),
    with_files(
        &[
            "import",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--artifact",
            "artifact.bin",
            "--store",
            "store",
            "--at",
            "150",
            "--json",
        ],
        ATTEST_FILES,
        &[ATTEST_OBJECT, ATTEST_LAYOUT],
    ),
    with_files(
        &[
            "import",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--artifact",
            "other.bin",
            "--store",
            "store",
            "--at",
            "150",
        ],
        ATTEST_FILES,
        &[ATTEST_OBJECT, ATTEST_LAYOUT],
    ),
    with_files(
        &[
            "import",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--artifact",
            "other.bin",
            "--store",
            "store",
            "--at",
            "150",
            "--json",
        ],
        ATTEST_FILES,
        &[ATTEST_OBJECT, ATTEST_LAYOUT],
    ),
    with_files(
        &[
            "import",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle-tampered.json",
            "--artifact",
            "artifact.bin",
            "--store",
            "store",
            "--at",
            "150",
        ],
        ATTEST_FILES,
        &[ATTEST_OBJECT, ATTEST_LAYOUT],
    ),
    with_files(
        &[
            "import",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--artifact",
            "artifact.bin",
            "--store",
            "store",
            "--at",
            "5",
            "--json",
        ],
        ATTEST_FILES,
        &[ATTEST_OBJECT, ATTEST_LAYOUT],
    ),
    with_files(
        &[
            "import",
            "--expected",
            "identity-tree.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--artifact",
            "artifact.bin",
            "--store",
            "store",
            "--at",
            "150",
        ],
        ATTEST_FILES,
        &[ATTEST_OBJECT, ATTEST_LAYOUT],
    ),
    with_files(
        &[
            "import",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--artifact",
            "missing.bin",
            "--store",
            "store",
            "--at",
            "150",
        ],
        ATTEST_FILES,
        &[ATTEST_OBJECT, ATTEST_LAYOUT],
    ),
    with_files(
        &[
            "import",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--artifact",
            ".",
            "--store",
            "store",
            "--at",
            "150",
            "--json",
        ],
        ATTEST_FILES,
        &[ATTEST_OBJECT, ATTEST_LAYOUT],
    ),
    with_files(
        &[
            "import",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--artifact",
            "artifact.bin",
            "--store",
            "identity.json",
            "--at",
            "150",
            "--json",
        ],
        ATTEST_FILES,
        &[],
    ),
    with_files(
        &[
            "import",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--artifact",
            "artifact.bin",
            "--store",
            "deep/er/store",
            "--at",
            "150",
        ],
        ATTEST_FILES,
        &["deep/er/store/LAYOUT"],
    ),
];

const SCAN_INPUT: &str = "input";
const SCAN_TEXT: &[u8] = b"a,b,,c\n";
/// Bytes of every value, in a pattern that crosses the 16-byte vector and
/// the 64 KiB read-chunk boundaries (65 536, 65 537 and more than two chunks).
const fn scan_pattern<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    let mut at = 0;
    while at < N {
        bytes[at] = ((at * 131 + 7) % 256) as u8;
        at += 1;
    }
    bytes
}
const SCAN_16: &[u8] = &scan_pattern::<16>();
const SCAN_17: &[u8] = &scan_pattern::<17>();
const SCAN_CHUNK: &[u8] = &scan_pattern::<65_536>();
const SCAN_CHUNK_PLUS_1: &[u8] = &scan_pattern::<65_537>();
const SCAN_MANY: &[u8] = &scan_pattern::<131_089>();

/// A run of `args` over `input` holding `contents`.
macro_rules! scan_case {
    ($args:expr, $contents:expr $(,)?) => {
        with_files($args, &[(SCAN_INPUT, $contents)], &[])
    };
}

const SIMD_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&[]),
    args(&["bogus"]),
    args(&["scan", "--help"]),
    args(&["scan"]),
    args(&["scan", SCAN_INPUT]),
    args(&["scan", "--delimiter", "1"]),
    args(&["scan", SCAN_INPUT, "--delimiter"]),
    args(&["scan", SCAN_INPUT, "--delimiter", "x"]),
    args(&["scan", SCAN_INPUT, "--delimiter", ""]),
    args(&["scan", SCAN_INPUT, "--delimiter", "256"]),
    args(&["scan", SCAN_INPUT, "--delimiter", "99999999999999999999999"]),
    args(&["scan", SCAN_INPUT, "--delimiter", "1", "--delimiter", "2"]),
    args(&["scan", SCAN_INPUT, "--delimiter", "1", "--profile", "avx2"]),
    args(&["scan", "missing", "--delimiter", "1", "--profile", "avx512"]),
    args(&["scan", SCAN_INPUT, "--delimiter", "1", "--profile", "sve2"]),
    args(&["scan", SCAN_INPUT, "--delimiter", "1", "--profile", "rvv1"]),
    args(&["scan", SCAN_INPUT, "--delimiter", "1", "--profile", "nope"]),
    args(&["scan", SCAN_INPUT, "--delimiter", "1", "--profile"]),
    args(&[
        "scan",
        SCAN_INPUT,
        "--delimiter",
        "1",
        "--profile",
        "baseline128",
        "--profile",
        "baseline128",
    ]),
    args(&["scan", SCAN_INPUT, "--delimiter", "1", "--json", "--json"]),
    args(&["scan", SCAN_INPUT, "other", "--delimiter", "1"]),
    args(&["scan", SCAN_INPUT, "--delimiter", "1", "-x"]),
    args(&["scan", "--delimiter", "1", "--", "-x"]),
    args(&["scan", SCAN_INPUT, "--delimiter", "1", "--help"]),
    args(&["scan", SCAN_INPUT, "--delimiter", "--json"]),
    args(&["scan", "missing", "--delimiter", "1"]),
    args(&["scan", "missing", "--delimiter", "1", "--json"]),
    with_files(
        &["scan", "dir", "--delimiter", "1"],
        &[("dir/file", b"x")],
        &[],
    ),
    scan_case!(&["scan", SCAN_INPUT, "--delimiter", "44"], SCAN_TEXT),
    scan_case!(
        &["scan", SCAN_INPUT, "--delimiter", "044", "--json"],
        SCAN_TEXT
    ),
    scan_case!(
        &["scan", "--delimiter", "44", "--json", SCAN_INPUT],
        SCAN_TEXT
    ),
    scan_case!(&["scan", "--", SCAN_INPUT, "--delimiter", "10"], SCAN_TEXT),
    scan_case!(&["scan", SCAN_INPUT, "--delimiter", "0"], b""),
    scan_case!(&["scan", SCAN_INPUT, "--delimiter", "0", "--json"], b""),
    scan_case!(
        &[
            "scan",
            SCAN_INPUT,
            "--delimiter",
            "255",
            "--profile",
            "baseline128"
        ],
        SCAN_16
    ),
    scan_case!(&["scan", SCAN_INPUT, "--delimiter", "7", "--json"], SCAN_17),
    scan_case!(&["scan", SCAN_INPUT, "--delimiter", "7"], SCAN_CHUNK),
    scan_case!(
        &["scan", SCAN_INPUT, "--delimiter", "138", "--json"],
        SCAN_CHUNK_PLUS_1
    ),
    scan_case!(&["scan", SCAN_INPUT, "--delimiter", "0"], SCAN_MANY),
    scan_case!(
        &["scan", SCAN_INPUT, "--delimiter", "255", "--json"],
        SCAN_MANY
    ),
];

/// The one source file of a `vesper-highlight` case.
const HIGHLIGHT_FILE: &str = "a.ves";
const HIGHLIGHT_OUTPUT: &str = "out.txt";

/// Sources that parse and check (Tier 1 has facts), with a hover, a live linear
/// binding, field leaves read and mutated, and linear and abortable effects.
const HIGHLIGHT_ARITH: &[u8] = b"// demo\nfn add(a: i64, b: i64) -> i64 {\n    a + b\n}\n\nfn main() -> i64 {\n    let s = \"hi\";\n    add(1, 2)\n}\n";
const HIGHLIGHT_LINEAR: &[u8] =
    b"fn take(x: i64) {}\nfn good(sink f: fn @linear() -> i64) {\n    take(f());\n}\n";
const HIGHLIGHT_FIELDS: &[u8] = b"copy struct Q {\n    a: i64\n}\ncopy struct P {\n    q: Q,\n    b: bool\n}\nfn bump(inout p: P) {\n    p.q.a = 7;\n}\nfn main() -> i64 {\n    let mut p = P { q: Q { a: 5 }, b: false };\n    bump(inout p);\n    p.q.a\n}\n";
const HIGHLIGHT_EFFECTS: &[u8] = b"//! [Channel] has two genuine local declaration kinds.\ncopy struct Channel {}\nlinear effect Channel {\n    fn read() -> i64;\n}\neffect Clock {\n    fn tick() -> u64;\n}\nfn main() -> i64 {\n    42\n}\n";
const HIGHLIGHT_SHADOW: &[u8] =
    b"fn main() -> i64 {\n    let x = 1;\n    let x = wrapping_add(x, 1);\n    x\n}\n";
/// Sources that do not parse or check: Tier 0 with a fallback reason.
const HIGHLIGHT_SYNTAX: &[u8] = b"fn a( {";
const HIGHLIGHT_CHECK: &[u8] = b"fn main() -> i64 { let x: i64 = \"s\"; x }\n";
/// Text the HTML and JSON writers escape, and non-ASCII text.
const HIGHLIGHT_SPECIAL: &[u8] =
    "fn \u{e9}() -> i64 { \"<&>\\\"\" }\n// \u{1f600} <b>\t\u{1}\n".as_bytes();
/// Line terminators: CRLF, lone CR, LF then CR, a mix, and none.
const HIGHLIGHT_CRLF: &[u8] = b"fn a() {\r\n  let x = 1;\r\n}\r\n";
const HIGHLIGHT_CR: &[u8] = b"fn a() {\r  let x = 1;\r}";
const HIGHLIGHT_LF_CR: &[u8] = b"fn a() {\n\r  let x = 1;\n}\n\n\n";
const HIGHLIGHT_MIXED: &[u8] = b"fn t() { // a\r\n// b\r}\n";
const HIGHLIGHT_EMPTY: &[u8] = b"";
const HIGHLIGHT_ONE_BYTE: &[u8] = b"x";
const HIGHLIGHT_LONE_CR: &[u8] = b"\r";
const HIGHLIGHT_LONE_CRLF: &[u8] = b"\r\n";
const HIGHLIGHT_BLANK_LINES: &[u8] = b"\n\n\n";
/// More than nine lines, so the line numbers are two digits wide.
const HIGHLIGHT_TWELVE_LINES: &[u8] = b"fn a() -> i64 {\n    let b = 1;\n    let c = 2;\n    let d = 3;\n    let e = 4;\n    let f = 5;\n    let g = 6;\n    let h = 7;\n    let i = 8;\n    let j = 9;\n    b + c\n}\n";
/// Not UTF-8.
const HIGHLIGHT_NOT_UTF8: &[u8] = b"fn \xff() {}";

/// The line numbers of a source of this many lines are three digits wide.
const HIGHLIGHT_LONG_LINES: usize = 105;

/// Each source in each way of writing it.
const HIGHLIGHT_FORMATS: &[&[&str]] = &[
    &["--html"],
    &["--html", "--theme", "dawn", "--no-line-numbers"],
    &["--ansi"],
    &["--ansi", "--theme", "dawn", "--tier", "0"],
    &["--json"],
    &["--json", "--tier", "0", "--theme", "vesper-dawn"],
    &["--html", "--tier", "0"],
];

/// The cases that vary in the source: every format over each source.
fn highlight_generated() -> Vec<Case> {
    let long: &'static [u8] = {
        let mut text = String::new();
        for line in 0..HIGHLIGHT_LONG_LINES {
            text.push_str(&format!("fn f{line}() -> i64 {{ {line} }}\n"));
        }
        Box::leak(text.into_bytes().into_boxed_slice())
    };
    let sources: [&'static [u8]; 22] = [
        HIGHLIGHT_ARITH,
        HIGHLIGHT_LINEAR,
        HIGHLIGHT_FIELDS,
        HIGHLIGHT_EFFECTS,
        HIGHLIGHT_SHADOW,
        HIGHLIGHT_SYNTAX,
        HIGHLIGHT_CHECK,
        HIGHLIGHT_SPECIAL,
        HIGHLIGHT_CRLF,
        HIGHLIGHT_CR,
        HIGHLIGHT_LF_CR,
        HIGHLIGHT_MIXED,
        HIGHLIGHT_EMPTY,
        HIGHLIGHT_ONE_BYTE,
        HIGHLIGHT_LONE_CR,
        HIGHLIGHT_LONE_CRLF,
        HIGHLIGHT_BLANK_LINES,
        HIGHLIGHT_TWELVE_LINES,
        HIGHLIGHT_NOT_UTF8,
        long,
        b"// only a comment",
        b"fn main() -> i64 { 1 }",
    ];
    let mut cases = vec![];
    for source in sources {
        let files: &'static [(&'static str, &'static [u8])] =
            Box::leak(Box::new([(HIGHLIGHT_FILE, source)]));
        for format in HIGHLIGHT_FORMATS {
            let mut args: Vec<&'static str> = format.to_vec();
            args.push(HIGHLIGHT_FILE);
            let args: &'static [&'static str] = Box::leak(args.into_boxed_slice());
            cases.push(with_files(args, files, &[]));
        }
    }
    cases
}

const HIGHLIGHT_SOURCE_FILES: &[(&str, &[u8])] = &[(HIGHLIGHT_FILE, HIGHLIGHT_ARITH)];

const HIGHLIGHT_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&["--help", "--bogus"]),
    args(&["--bogus", "--help"]),
    args(&["--html", "-h", "--tier", "9"]),
    args(&[]),
    args(&["--css"]),
    args(&["--css", "--css"]),
    args(&["--css", "--theme", "dawn"]),
    args(&["--css", HIGHLIGHT_FILE]),
    args(&["--css", "--html"]),
    args(&["--html", "--ansi", HIGHLIGHT_FILE]),
    args(&["--ansi", "--json", HIGHLIGHT_FILE]),
    args(&["--json", "--css"]),
    args(&["--html", "--html"]),
    args(&["--theme"]),
    args(&["--theme", "midnight", HIGHLIGHT_FILE]),
    args(&["--theme", "dusk", "--theme", "dawn", HIGHLIGHT_FILE]),
    args(&["--tier"]),
    args(&["--tier", "2", HIGHLIGHT_FILE]),
    args(&["--tier", "", HIGHLIGHT_FILE]),
    args(&["-o"]),
    args(&["--bogus"]),
    args(&["-x", HIGHLIGHT_FILE]),
    args(&["-"]),
    args(&[HIGHLIGHT_FILE, "other.ves"]),
    args(&["missing.ves"]),
    args(&["--html", "missing.ves"]),
    args(&["."]),
    args(&[""]),
    with_files(&["--css", "-o", HIGHLIGHT_OUTPUT], &[], &[HIGHLIGHT_OUTPUT]),
    with_files(&["--css", "-o", "missing/dir/out.css"], &[], &[]),
    with_files(
        &["--html", "-o", HIGHLIGHT_OUTPUT, HIGHLIGHT_FILE],
        HIGHLIGHT_SOURCE_FILES,
        &[HIGHLIGHT_OUTPUT],
    ),
    with_files(
        &["-o", HIGHLIGHT_OUTPUT, "--json", HIGHLIGHT_FILE],
        HIGHLIGHT_SOURCE_FILES,
        &[HIGHLIGHT_OUTPUT],
    ),
    with_files(
        &[
            "--ansi",
            "-o",
            HIGHLIGHT_OUTPUT,
            "--tier",
            "0",
            HIGHLIGHT_FILE,
        ],
        HIGHLIGHT_SOURCE_FILES,
        &[HIGHLIGHT_OUTPUT],
    ),
    with_files(
        &["--html", "-o", "", HIGHLIGHT_FILE],
        HIGHLIGHT_SOURCE_FILES,
        &[],
    ),
    with_files(&[HIGHLIGHT_FILE], HIGHLIGHT_SOURCE_FILES, &[]),
    with_files(
        &["--ansi", HIGHLIGHT_FILE, "--theme", "dawn"],
        HIGHLIGHT_SOURCE_FILES,
        &[],
    ),
    with_files(
        &["--no-line-numbers", "--html", HIGHLIGHT_FILE],
        HIGHLIGHT_SOURCE_FILES,
        &[],
    ),
    with_files(
        &["--no-line-numbers", "--json", HIGHLIGHT_FILE],
        HIGHLIGHT_SOURCE_FILES,
        &[],
    ),
    with_files(
        &["--tier", "1", "--tier", "0", "--html", HIGHLIGHT_FILE],
        HIGHLIGHT_SOURCE_FILES,
        &[],
    ),
];

/// The modules `vesper-fuzz` and `vesper-refute` run over: Crucible's
/// integration fixtures and the native coverage ones (`tests/fixtures/fuzz`).
const FUZZ_MODULE: &[u8] = include_bytes!("fixtures/fuzz/fuzz.ves");
const MAGIC_MODULE: &[u8] = include_bytes!("fixtures/fuzz/magic.ves");
/// A module that does not check, and a saved tape that overflows
/// `midpoint(255, 255)`, one that does not parse and one that fails to start.
const BROKEN_MODULE: &[u8] = b"fn broken( {\n";
const OVERFLOW_TAPE: &[u8] = b"vesper-crucible-tape/1\nff\nff\n";
const PASSING_TAPE: &[u8] = b"vesper-crucible-tape/1\n1\n2\n";
const HEADERLESS_TAPE: &[u8] = b"ff\nff\n";
const WRONG_HEADER_TAPE: &[u8] = b"vesper-crucible-tape/9\nff\n";
const BAD_VALUE_TAPE: &[u8] = b"vesper-crucible-tape/1\nff\nxyz\n";
const FUZZ_FILES: &[(&str, &[u8])] = &[("fuzz.ves", FUZZ_MODULE), ("magic.ves", MAGIC_MODULE)];
const FUZZ_SCRIPT: &[u8] = b"\xef\xbb\xbf#!/usr/bin/env vesper\r\n//! Counterexamples.\r\nfn midpoint(a:u8,b:u8)->u8 eff [Fail[ArithOverflow]]{(a+b)/2}\n";
const REFUTE_MANIFEST: &[u8] = b"//! ```loom\r\n//! [package]\r\n//! name = \"sample\"\r\n//! ```\r\nfn positive(x:i64)->bool{x>0}\n";
const FUZZ_BROKEN_FILES: &[(&str, &[u8])] =
    &[("fuzz.ves", FUZZ_MODULE), ("broken.ves", BROKEN_MODULE)];
const FUZZ_CORPUS_FILES: &[(&str, &[u8])] = &[
    ("fuzz.ves", FUZZ_MODULE),
    ("corpus/0-passing.tape", PASSING_TAPE),
    ("corpus/1-overflow.tape", OVERFLOW_TAPE),
    ("corpus/ignored.txt", b"not a tape"),
];
const FUZZ_BAD_CORPUS_FILES: [&[(&str, &[u8])]; 4] = [
    &[("fuzz.ves", FUZZ_MODULE), ("c/a.tape", HEADERLESS_TAPE)],
    &[("fuzz.ves", FUZZ_MODULE), ("c/a.tape", WRONG_HEADER_TAPE)],
    &[("fuzz.ves", FUZZ_MODULE), ("c/a.tape", BAD_VALUE_TAPE)],
    &[("fuzz.ves", FUZZ_MODULE), ("c/a.tape/x", b"")],
];

/// The first run of a campaign, writing its corpus and a regression file.
const FUZZ_FIRST_RUN: &[&str] = &[
    "fuzz.ves",
    "--target",
    "midpoint_safe",
    "--execs",
    "300",
    "--corpus",
    "corpus",
];
const FUZZ_FIRST_FAILURE: &[&str] = &[
    "fuzz.ves",
    "--target",
    "midpoint",
    "--regressions",
    "regressions.ves",
];

const FUZZ_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&["fuzz.ves", "--help", "--bogus"]),
    args(&["--bogus", "--help"]),
    args(&[]),
    with_files(&["fuzz.ves"], FUZZ_FILES, &[]),
    with_files(&["--target", "midpoint"], FUZZ_FILES, &[]),
    with_files(&["fuzz.ves", "--target"], FUZZ_FILES, &[]),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--execs"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--execs", "x"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--execs", "0"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--execs", "10000001"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--execs", "-5"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--seed", "zz"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--seed", "0x"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint",
            "--seed",
            "18446744073709551616",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--fuel", "0"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--fuel"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--bogus"],
        FUZZ_FILES,
        &[],
    ),
    with_files(&["fuzz.ves", "--target", "midpoint", "-"], FUZZ_FILES, &[]),
    with_files(
        &["fuzz.ves", "other.ves", "--target", "midpoint"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint",
            "--native",
            "--native-coverage",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(&["fuzz.ves", "--target", "nosuch"], FUZZ_FILES, &[]),
    with_files(&["fuzz.ves", "--target", "takes_tuple"], FUZZ_FILES, &[]),
    with_files(&["missing.ves", "--target", "midpoint"], FUZZ_FILES, &[]),
    with_files(
        &["broken.ves", "--target", "midpoint"],
        FUZZ_BROKEN_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint",
            "--differential",
            "clamp",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint",
            "--differential",
            "nosuch",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--native"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves", "--target", "ignore", "--native", "--execs", "20",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(&["fuzz.ves", "--target", "midpoint"], FUZZ_FILES, &[]),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--seed", "1"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--seed", "0x2a"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--random"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--execs", "3"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--fuel", "2"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint_safe", "--execs", "1500"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint_safe",
            "--execs",
            "400",
            "--random",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "min_is_at_most_a",
            "--execs",
            "500",
            "--seed",
            "7",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "not_magic", "--execs", "500"],
        FUZZ_FILES,
        &[],
    ),
    with_files(&["fuzz.ves", "--target", "positive"], FUZZ_FILES, &[]),
    with_files(
        &["fuzz.ves", "--target", "square_is_nonnegative"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "small_square", "--execs", "400"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint_safe",
            "--differential",
            "midpoint_drift",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint_safe",
            "--differential",
            "midpoint_drift",
            "--random",
            "--execs",
            "3000",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint_safe",
            "--differential",
            "midpoint_safe",
            "--execs",
            "100",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves", "--target", "clamp", "--native", "--execs", "100",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "clamp",
            "--native",
            "--differential",
            "clamp",
            "--execs",
            "50",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["magic.ves", "--target", "unlock", "--native-coverage"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "magic.ves",
            "--target",
            "gate",
            "--native-coverage",
            "--execs",
            "3000",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "magic.ves",
            "--target",
            "unlock",
            "--native-coverage",
            "--random",
            "--execs",
            "300",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--native-coverage"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint_safe",
            "--native-coverage",
            "--execs",
            "300",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint_safe",
            "--differential",
            "midpoint_drift",
            "--native-coverage",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "magic.ves",
            "--target",
            "unlock",
            "--native-coverage",
            "--fuel",
            "3",
            "--execs",
            "200",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(FUZZ_FIRST_FAILURE, FUZZ_FILES, &["regressions.ves"]),
    after(
        &[FUZZ_FIRST_FAILURE],
        FUZZ_FIRST_FAILURE,
        FUZZ_FILES,
        &["regressions.ves"],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint",
            "--regressions",
            "broken.ves",
        ],
        FUZZ_BROKEN_FILES,
        &["broken.ves"],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint",
            "--regressions",
            "nodir/regressions.ves",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--regressions", "."],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "clamp",
            "--differential",
            "clamp",
            "--regressions",
            "regressions.ves",
        ],
        FUZZ_FILES,
        &["regressions.ves"],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint",
            "--native-coverage",
            "--regressions",
            "native.ves",
        ],
        FUZZ_FILES,
        &["native.ves"],
    ),
    with_files(FUZZ_FIRST_RUN, FUZZ_FILES, &[]),
    after(&[FUZZ_FIRST_RUN], FUZZ_FIRST_RUN, FUZZ_FILES, &[]),
    after(
        &[FUZZ_FIRST_RUN],
        &[
            "fuzz.ves",
            "--target",
            "midpoint_safe",
            "--execs",
            "100",
            "--corpus",
            "corpus",
            "--seed",
            "3",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--corpus", "corpus"],
        FUZZ_CORPUS_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint",
            "--corpus",
            "corpus",
            "--regressions",
            "regressions.ves",
        ],
        FUZZ_CORPUS_FILES,
        &["regressions.ves"],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--target",
            "midpoint_safe",
            "--corpus",
            "corpus",
            "--execs",
            "50",
        ],
        FUZZ_CORPUS_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--corpus", "c"],
        FUZZ_BAD_CORPUS_FILES[0],
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--corpus", "c"],
        FUZZ_BAD_CORPUS_FILES[1],
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--corpus", "c"],
        FUZZ_BAD_CORPUS_FILES[2],
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--corpus", "c"],
        FUZZ_BAD_CORPUS_FILES[3],
        &[],
    ),
    with_files(
        &["fuzz.ves", "--target", "midpoint", "--corpus", "fuzz.ves"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "script.ves",
            "--target",
            "midpoint",
            "--regressions",
            "out.ves",
        ],
        &[("script.ves", FUZZ_SCRIPT)],
        &["out.ves"],
    ),
];

const REFUTE_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&["fuzz.ves", "--help", "--bogus"]),
    args(&[]),
    with_files(&["fuzz.ves"], FUZZ_FILES, &[]),
    with_files(&["--contract", "positive"], FUZZ_FILES, &[]),
    with_files(&["fuzz.ves", "--contract"], FUZZ_FILES, &[]),
    with_files(&["fuzz.ves", "--requires"], FUZZ_FILES, &[]),
    with_files(
        &["fuzz.ves", "--contract", "positive", "--bogus"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--contract", "positive", "--native"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--contract", "positive", "--random"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "other.ves", "--contract", "positive"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--contract", "positive", "--execs", "0"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--contract", "positive", "--seed", "nope"],
        FUZZ_FILES,
        &[],
    ),
    with_files(&["fuzz.ves", "--contract", "nosuch"], FUZZ_FILES, &[]),
    with_files(&["fuzz.ves", "--contract", "clamp"], FUZZ_FILES, &[]),
    with_files(&["fuzz.ves", "--contract", "takes_tuple"], FUZZ_FILES, &[]),
    with_files(&["missing.ves", "--contract", "positive"], FUZZ_FILES, &[]),
    with_files(
        &["broken.ves", "--contract", "positive"],
        FUZZ_BROKEN_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--contract",
            "not_magic",
            "--requires",
            "nosuch",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--contract", "not_magic", "--requires", "clamp"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--contract", "min_is_at_most_a"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--refute",
            "--target",
            "min_is_at_most_a",
            "--execs",
            "50",
            "--seed",
            "9",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(&["fuzz.ves", "--contract", "not_magic"], FUZZ_FILES, &[]),
    with_files(&["fuzz.ves", "--contract", "positive"], FUZZ_FILES, &[]),
    with_files(
        &["fuzz.ves", "--contract", "positive", "--seed", "0x2a"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--contract",
            "not_magic",
            "--requires",
            "positive",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--contract", "square_is_nonnegative"],
        FUZZ_FILES,
        &[],
    ),
    with_files(&["fuzz.ves", "--contract", "small_square"], FUZZ_FILES, &[]),
    with_files(
        &[
            "fuzz.ves",
            "--contract",
            "small_square",
            "--native-coverage",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--contract",
            "not_magic",
            "--native-coverage",
            "--execs",
            "800",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--contract",
            "min_is_at_most_a",
            "--native-coverage",
            "--execs",
            "300",
        ],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &["fuzz.ves", "--contract", "positive", "--fuel", "2"],
        FUZZ_FILES,
        &[],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--contract",
            "positive",
            "--regressions",
            "refuted.ves",
        ],
        FUZZ_FILES,
        &["refuted.ves"],
    ),
    after(
        &[&[
            "fuzz.ves",
            "--contract",
            "positive",
            "--regressions",
            "refuted.ves",
        ]],
        &[
            "fuzz.ves",
            "--contract",
            "positive",
            "--regressions",
            "refuted.ves",
        ],
        FUZZ_FILES,
        &["refuted.ves"],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--contract",
            "small_square",
            "--regressions",
            "refuted.ves",
        ],
        FUZZ_FILES,
        &["refuted.ves"],
    ),
    with_files(
        &[
            "fuzz.ves",
            "--contract",
            "positive",
            "--regressions",
            "broken.ves",
        ],
        FUZZ_BROKEN_FILES,
        &["broken.ves"],
    ),
    with_files(
        &[
            "manifest.ves",
            "--contract",
            "positive",
            "--regressions",
            "out.ves",
        ],
        &[("manifest.ves", REFUTE_MANIFEST)],
        &["out.ves"],
    ),
];

/// The source file and the card of a `vesper-shot` case.
const SHOT_FILE: &str = "a.ves";
const SHOT_OUTPUT: &str = "out.svg";

/// A program whose queries the checker answers (a binding site, from the
/// hover table) and whose caret lines point at tokens.
const SHOT_QUERY: &[u8] = b"fn add(a: u64, b: u64) -> u64 {\n    let c = wrapping_add(a, b);\n      //^?\n    c\n}\nfn main() -> u64 {\n    let x = add(1, 2);\n      //^?\n    x\n}\n";
/// The checker answers nothing for `add`; the author's fallback is shown.
const SHOT_FALLBACK: &[u8] = b"fn add(a: u64, b: u64) -> u64 {\n    wrapping_add(a, b)\n}\nfn main() -> u64 {\n    add(1, 2)\n//  ^? an author's fallback\n}\n";
const SHOT_NOTES: &[u8] = b"@shot(title = 'notes <&>', theme = \"dawn\", dpi = 2,)\nfn main() -> u64 {\n    let x = 1; //^! trailing note\n    //  ^! a note under x\n    x\n}\n";
const SHOT_COUNTER: &[u8] = b"@shot(title = 'counter.vsp \xe2\x80\x94 a linear effect with handler state')\nlinear effect Counter {\n    fn next() -> i64;\n}\n\nfn main() -> i64 {\n    handle Fail[ArithOverflow] in {\n        handle Counter state counter = 0 in {\n            Counter::next() + Counter::next()\n        } with {\n            return (value, counter) => value + counter,\n            next(counter, resume) => resume(counter, wrapping_add(counter, 1)), //^! one-shot resume\n        }\n    } with {\n        return value => value,\n        raise(overflow, resume) => -1,\n    }\n}\n";
const SHOT_LIGATURES: &[u8] = b"fn f(a: i64, b: i64) -> bool {\n    a != b && a <= b || a >= b || a == b => a -> b :: c .. d |> e <- f /* g */ // h\n}\n";
const SHOT_UNICODE: &[u8] = "fn \u{e9}\u{e8}() -> u64 {\n    // \u{a7} \u{2190} \u{ab} \u{bb} \u{1f980} \u{2227} \u{2192} \u{b7} \u{ac} \u{3b1}\n    let s = \"caf\u{e9} \u{1f600}\";\n    0\n}\n".as_bytes();
const SHOT_TABS: &[u8] = b"fn main() {\n\tlet x = 1;\n\t\tlet y\t= 2;\n}\n";
const SHOT_CRLF: &[u8] = b"fn main() {\r\n    let x = 1;\r\n    //  ^! note\r\n}\r\n";
const SHOT_BLANKS: &[u8] = b"\n\n  \nfn a() {}\n\n\nfn b() {}\n\n\n";
const SHOT_NO_NEWLINE: &[u8] = b"fn a() {}";
const SHOT_CHECK_FAILS: &[u8] = b"fn main() -> i64 { let x: i64 = \"s\"; x }\n";
const SHOT_SYNTAX_FAILS: &[u8] = b"fn a( {\n";
const SHOT_VERIFY_OK: &[u8] = b"fn main() -> u64 {\n    0\n}\n";
const SHOT_VERIFY_RUNTIME: &[u8] = b"fn main() -> u64 {\n    1\n}\n";
const SHOT_VERIFY_FENCE: &[u8] = b"fn main() {\n  ```\n}\n";
const SHOT_VERIFY_TILDE: &[u8] = b"fn main() {\n    ~~~\n}\n";
const SHOT_STRING_DIRECTIVE: &[u8] = b"fn main() {\n    let s = \"\n    //^? not a directive\n\";\n    /* \n    //^! nor this\n    */\n}\n";
const SHOT_NOT_UTF8: &[u8] = b"fn \xff() {}\n";

/// The sources of the directive errors and their limits.
const SHOT_BAD_SOURCES: &[&[u8]] = &[
    b"",
    b"\n\n",
    b"@shot(title = 'only a header')\n",
    b"@shot(title = 'a')\n@shot(title = 'b')\nfn a() {}\n",
    b"fn a() {}\n@shot(title = 'late')\n",
    b"@shot(\nfn a() {}\n",
    b"@shot title = 'x')\nfn a() {}\n",
    b"@shot(theme = \"midnight\")\nfn a() {}\n",
    b"@shot(dpi = 0)\nfn a() {}\n",
    b"@shot(dpi = 5)\nfn a() {}\n",
    b"@shot(dpi = x)\nfn a() {}\n",
    b"@shot(colour = 'red')\nfn a() {}\n",
    b"@shot(title = unquoted)\nfn a() {}\n",
    b"@shot(title = 'open)\nfn a() {}\n",
    b"@shot(title = 'a', title = 'b')\nfn a() {}\n",
    b"@shot(title = 'a' theme = 'dusk')\nfn a() {}\n",
    b"@shot()\nfn a() {}\n",
    b"@shot(title = 'esc \\' \\\\ \\n')\nfn a() {}\n",
    b"//^! no code above\nfn a() {}\n",
    b"fn a() {}\n\n//^! blank above\n",
    b"fn a() {}\n   //^! beyond the end of the line above here\n",
    b"fn a() {}\n//  ^! \n",
    b"fn a() {}  //^? trailing query\n",
    b"fn a() {}  //^!\n",
    b"fn a() {}\n//^?\n",
    b"fn a() {\n// ^?\n}\n",
    b"fn a() {}\x01\n",
    b"fn a() {}\x7f\n",
    b"fn a() {}\n\xc2\x85\n",
];

/// Sources that run into a limit, built at run time.
fn shot_limit_sources() -> Vec<&'static [u8]> {
    let mut sources: Vec<&'static [u8]> = vec![];
    let lines = |n: usize| -> String { (0..n).map(|i| format!("fn f{i}() {{}}\n")).collect() };
    sources.push(Box::leak(lines(400).into_bytes().into_boxed_slice()));
    sources.push(Box::leak(lines(401).into_bytes().into_boxed_slice()));
    sources.push(Box::leak(
        format!("{}\n", "x".repeat(320))
            .into_bytes()
            .into_boxed_slice(),
    ));
    sources.push(Box::leak(
        format!("{}\n", "x".repeat(321))
            .into_bytes()
            .into_boxed_slice(),
    ));
    sources.push(Box::leak(
        format!("{}\n", "\u{e9}".repeat(321))
            .into_bytes()
            .into_boxed_slice(),
    ));
    let notes = |n: usize| -> String {
        let mut text = String::from("fn a() {}\n");
        for _ in 0..n {
            text.push_str("//  ^! note\n");
        }
        text
    };
    sources.push(Box::leak(notes(32).into_bytes().into_boxed_slice()));
    sources.push(Box::leak(notes(33).into_bytes().into_boxed_slice()));
    sources.push(Box::leak(
        format!("fn a() {{}}\n//^! {}\n", "n".repeat(160))
            .into_bytes()
            .into_boxed_slice(),
    ));
    sources.push(Box::leak(
        format!("fn a() {{}}\n//^! {}\n", "n".repeat(161))
            .into_bytes()
            .into_boxed_slice(),
    ));
    sources.push(Box::leak(
        format!("@shot(title = '{}')\nfn a() {{}}\n", "t".repeat(160))
            .into_bytes()
            .into_boxed_slice(),
    ));
    sources.push(Box::leak(
        format!("@shot(title = '{}')\nfn a() {{}}\n", "t".repeat(161))
            .into_bytes()
            .into_boxed_slice(),
    ));
    // The file size ceiling, 64 KiB: at it and one byte over.
    let mut at_limit = vec![b'\n'; 65536];
    at_limit[..9].copy_from_slice(b"fn a() {}");
    sources.push(Box::leak(at_limit.into_boxed_slice()));
    sources.push(Box::leak(vec![b'\n'; 65537].into_boxed_slice()));
    sources
}

/// Each way of drawing a card that works from any source.
/// Cards whose text HarfBuzz normalizes, reorders or hides: combining marks
/// and the letters they compose, default-ignorable characters, the fixed-width
/// spaces and the fraction slash.
const SHOT_SHAPING: &[&[u8]] = &[
    "fn main() {\n    // e\u{301} a\u{300}\u{323} o\u{308} \u{1d5} \u{1e69} x\u{34f}\u{301} \u{0301}\n}\n"
        .as_bytes(),
    "fn \u{c5}\u{c7}\u{f1}() {\n    let s = \"A\u{30a} C\u{327} n\u{303} \u{1d6} \u{1ea5} \u{1ea1}\u{302}\u{301}\";\n}\n"
        .as_bytes(),
    "fn main() {\n    // a\u{200b}b c\u{200c}d e\u{200d}f g\u{ad}h i\u{2060}j k\u{fe0f}l\n    let x = 1; //^! n\u{200b}ote\n}\n"
        .as_bytes(),
    "fn main() {\n    // a\u{2000}b\u{2001}c\u{2002}d\u{2003}e\u{2004}f\u{2005}g\u{2006}h\u{2007}i\u{2008}j\u{2009}k\u{200a}l\u{a0}m\u{202f}n\u{205f}o\u{3000}p\n}\n"
        .as_bytes(),
    "fn main() {\n    // 1\u{2044}2 12\u{2044}34 a\u{2044}b 5\u{2044} \u{2044}6 7\u{2044}8\u{2044}9\n}\n"
        .as_bytes(),
    "fn main() {\n    // -\u{ad}> =\u{200b}= <\u{34f}= !\u{301}= -> => == != <= >= :: ..\n}\n"
        .as_bytes(),
    "fn main() {\n    // \u{1f468}\u{200d}\u{1f469} \u{1f44d}\u{1f3fb} \u{1f1e6}\u{1f1e7} 2\u{fe0f}\u{20e3} \u{2764}\u{fe0f} \u{e0020}\n}\n"
        .as_bytes(),
    "fn main() {\n    // \u{3b1}\u{301} \u{3b9}\u{308}\u{301} \u{43a}\u{306} \u{438}\u{306} \u{4e2d}\n}\n"
        .as_bytes(),
    "fn main() {\n    // \u{ac00}\u{d55c} \u{3131} \u{d55c}\u{ae00} a\u{c548}\u{b155}\n}\n".as_bytes(),
];

const SHOT_FORMATS: &[&[&str]] = &[
    &["--no-cache"],
    &["--no-cache", "--json"],
    &["--no-cache", "--theme", "dawn", "--embed-font"],
    &[
        "--no-cache",
        "--dpi",
        "2",
        "--title",
        "A <b> & \"c\"",
        "--json",
    ],
];

const SHOT_PNG_OUTPUT: &str = "out.png";
/// The cache store of the cache cases, in the case's directory.
const SHOT_STORE: &str = "cache";
/// The layout marker of a store, and the record of a card of
/// `SHOT_VERIFY_OK` drawn as SVG with the default theme (in the shard its key
/// gives), whose output object a store of these two files lacks.
const SHOT_STORE_MARKER: &[u8] = b"vesper-loom-cas layout 1\n";
const SHOT_RECORD_PATH: &str =
    "cache/derivations/v1/c5/c58a99917b5de6408913f5f0c666ff71069452ace92798324907eabdde80cfba";
const SHOT_RECORD: &[u8] = b"VLDR\x01\x00\x00\x00\x03\x01\x85\x9c\x09\xe2&\xb8\xb4\xb5\xef\xae\x1f\xf7Z\x9eu\x1d\xb3\xff\xd5h1f\x91\xf5\xa5\xfc$\xe1A=\xe9\xadVLDI\x01\x00\x00\x00\x03\x0b\x00\x00\x00vesper-shot\x13\x00\x00\x00vesper-shot-cache/1\x00\x02\x00\x00\x00\x06\x00\x00\x00format\x03\x00\x00\x00svg\x03\x00\x00\x00key@\x00\x00\x009b3909aa5a98748294e35fd317b5739d55cf2de05e2f42b7783e13b485c4a0ce\x01\x00\x00\x00\x06\x00\x00\x00source\x01\x01\xc1\x5c\xd9y\x09\x98\xc5{\xbc\x86\x1bg\x0d\xa4\xfdu\x0a:jIz\xc2\x92\x16\x12eEr\xae\xbaKZ";
/// The flags of a run that draws into the store, and what changes between
/// the run that fills it and the run that reads it: (first flags, second
/// flags, output).
const SHOT_CACHE_RUNS: &[(&[&str], &[&str], &str)] = &[
    (&[], &[], SHOT_OUTPUT),
    (&[], &["--json"], SHOT_OUTPUT),
    (&["--json"], &["--json"], SHOT_OUTPUT),
    (&[], &["--theme", "dawn"], SHOT_OUTPUT),
    (&[], &["--embed-font", "--json"], SHOT_OUTPUT),
    (&[], &["--title", "another"], SHOT_OUTPUT),
    (&["--verify"], &["--verify", "--json"], SHOT_OUTPUT),
    (&["--dpi", "2"], &["--dpi", "2"], SHOT_PNG_OUTPUT),
    (&["--dpi", "2"], &["--dpi", "2", "--json"], SHOT_PNG_OUTPUT),
    (&["--dpi", "2"], &["--dpi", "3", "--json"], SHOT_PNG_OUTPUT),
];
/// A string of this many characters makes a card of about 2,600 pixels.
const SHOT_WIDE_CHARS: usize = 300;
/// Scaled by 4 it is wider than a pixmap fills at once; by 2 it is not.
const SHOT_WIDE_DPIS: [&str; 2] = ["2", "4"];

/// The PNG formats: both themes, every scale, text and JSON.
const SHOT_PNG_FORMATS: &[&[&str]] = &[
    &["--no-cache"],
    &["--no-cache", "--json", "--theme", "dawn"],
    &["--no-cache", "--dpi", "2"],
    &["--no-cache", "--dpi", "3", "--json"],
    &[
        "--no-cache",
        "--dpi",
        "4",
        "--theme",
        "dawn",
        "--title",
        "A <b> & \"c\"",
    ],
];

/// The cards drawn as PNG: queries and notes (callouts and pins), a linear
/// token (the wavy underline), ligatures, other scripts, tabs and a long line.
const SHOT_PNG_SOURCES: &[&[u8]] = &[
    SHOT_QUERY,
    SHOT_NOTES,
    SHOT_COUNTER,
    SHOT_LIGATURES,
    SHOT_UNICODE,
    SHOT_TABS,
    SHOT_BLANKS,
];

/// The shaping cards drawn as PNG files too.
/// How many of the PNG formats the shaping cards use.
const SHOT_SHAPING_PNG_FORMATS: usize = 3;
const SHOT_SHAPING_PNG: &[usize] = &[0, 1, 2, 3, 4, 7, 8];

/// The cases that vary in the source: each format over the sources that
/// render, and the sources that do not.
fn shot_generated() -> Vec<Case> {
    let drawn: [&'static [u8]; 15] = [
        SHOT_QUERY,
        SHOT_FALLBACK,
        SHOT_NOTES,
        SHOT_COUNTER,
        SHOT_LIGATURES,
        SHOT_UNICODE,
        SHOT_TABS,
        SHOT_CRLF,
        SHOT_BLANKS,
        SHOT_NO_NEWLINE,
        SHOT_CHECK_FAILS,
        SHOT_SYNTAX_FAILS,
        SHOT_STRING_DIRECTIVE,
        SHOT_VERIFY_OK,
        SHOT_VERIFY_RUNTIME,
    ];
    let mut cases = vec![];
    for source in drawn {
        let files: &'static [(&'static str, &'static [u8])] =
            Box::leak(Box::new([(SHOT_FILE, source)]));
        for format in SHOT_FORMATS {
            let mut args: Vec<&'static str> = format.to_vec();
            args.extend([SHOT_FILE, "-o", SHOT_OUTPUT]);
            let args: &'static [&'static str] = Box::leak(args.into_boxed_slice());
            cases.push(with_files(args, files, &[SHOT_OUTPUT]));
        }
    }
    // The same cards as PNG files: compared by decoded pixels.
    for &source in SHOT_PNG_SOURCES {
        let files: &'static [(&'static str, &'static [u8])] =
            Box::leak(Box::new([(SHOT_FILE, source)]));
        for format in SHOT_PNG_FORMATS {
            let mut args: Vec<&'static str> = format.to_vec();
            args.extend([SHOT_FILE, "-o", SHOT_PNG_OUTPUT]);
            let args: &'static [&'static str] = Box::leak(args.into_boxed_slice());
            cases.push(with_files(args, files, &[SHOT_PNG_OUTPUT]));
        }
    }
    // Cards that need HarfBuzz's normalization, mark placement and spaces.
    for (n, &source) in SHOT_SHAPING.iter().enumerate() {
        let files: &'static [(&'static str, &'static [u8])] =
            Box::leak(Box::new([(SHOT_FILE, source)]));
        for format in SHOT_FORMATS {
            let mut args: Vec<&'static str> = format.to_vec();
            args.extend([SHOT_FILE, "-o", SHOT_OUTPUT]);
            let args: &'static [&'static str] = Box::leak(args.into_boxed_slice());
            cases.push(with_files(args, files, &[SHOT_OUTPUT]));
        }
        if SHOT_SHAPING_PNG.contains(&n) {
            for format in SHOT_PNG_FORMATS.iter().take(SHOT_SHAPING_PNG_FORMATS) {
                let mut args: Vec<&'static str> = format.to_vec();
                args.extend([SHOT_FILE, "-o", SHOT_PNG_OUTPUT]);
                let args: &'static [&'static str] = Box::leak(args.into_boxed_slice());
                cases.push(with_files(args, files, &[SHOT_PNG_OUTPUT]));
            }
        }
    }
    // A card wider than the 8191 device pixels a pixmap is filled in one go.
    let wide: &'static [u8] = Box::leak(
        format!(
            "fn main() {{ let s = \"{}\"; }}\n",
            "w".repeat(SHOT_WIDE_CHARS)
        )
        .into_bytes()
        .into_boxed_slice(),
    );
    let files: &'static [(&'static str, &'static [u8])] = Box::leak(Box::new([(SHOT_FILE, wide)]));
    for dpi in SHOT_WIDE_DPIS {
        let args: &'static [&'static str] = Box::leak(Box::new([
            "--no-cache",
            "--dpi",
            dpi,
            SHOT_FILE,
            "-o",
            SHOT_PNG_OUTPUT,
        ]));
        cases.push(with_files(args, files, &[SHOT_PNG_OUTPUT]));
    }
    // The cache: a first run draws the card into the store, a second finds it
    // there or, when the key differs, draws again.
    let leaked = |parts: &[&'static str], tail: &[&'static str]| -> &'static [&'static str] {
        let mut all: Vec<&'static str> = vec!["--store", SHOT_STORE];
        all.extend(parts);
        all.extend(tail);
        Box::leak(all.into_boxed_slice())
    };
    for source in [SHOT_VERIFY_OK, SHOT_NOTES] {
        let files: &'static [(&'static str, &'static [u8])] =
            Box::leak(Box::new([(SHOT_FILE, source)]));
        for &(first, second, output) in SHOT_CACHE_RUNS {
            let tail = [SHOT_FILE, "-o", output];
            let setup: &'static [&'static [&'static str]] =
                Box::leak(Box::new([leaked(first, &tail)]));
            let outputs: &'static [&'static str] = Box::leak(Box::new([output]));
            cases.push(after(setup, leaked(second, &tail), files, outputs));
        }
    }
    // Stores that cannot be used, and records that do not hold up.
    let bad_stores: [&'static [(&'static str, &'static [u8])]; 4] = [
        &[
            (SHOT_FILE, SHOT_VERIFY_OK),
            (SHOT_STORE, b"not a directory"),
        ],
        &[
            (SHOT_FILE, SHOT_VERIFY_OK),
            ("cache/LAYOUT", b"other layout\n"),
        ],
        &[
            (SHOT_FILE, SHOT_VERIFY_OK),
            ("cache/LAYOUT", SHOT_STORE_MARKER),
            (SHOT_RECORD_PATH, b"not a record"),
        ],
        &[
            (SHOT_FILE, SHOT_VERIFY_OK),
            ("cache/LAYOUT", SHOT_STORE_MARKER),
            (SHOT_RECORD_PATH, SHOT_RECORD),
        ],
    ];
    for files in bad_stores {
        cases.push(with_files(
            leaked(&[], &[SHOT_FILE, "-o", SHOT_OUTPUT]),
            files,
            &[SHOT_OUTPUT],
        ));
    }
    cases.push(with_files(
        &["--store", "missing/store", SHOT_FILE, "-o", SHOT_OUTPUT],
        Box::leak(Box::new([(SHOT_FILE, SHOT_VERIFY_OK)])),
        &[SHOT_OUTPUT],
    ));
    // The doctest verdict: passing, failing the run, failing the check, and
    // a fence in the example.
    for source in [
        SHOT_VERIFY_OK,
        SHOT_VERIFY_RUNTIME,
        SHOT_CHECK_FAILS,
        SHOT_SYNTAX_FAILS,
        SHOT_VERIFY_FENCE,
        SHOT_VERIFY_TILDE,
        SHOT_QUERY,
        SHOT_FALLBACK,
        SHOT_COUNTER,
    ] {
        let files: &'static [(&'static str, &'static [u8])] =
            Box::leak(Box::new([(SHOT_FILE, source)]));
        for extra in [
            &["--verify"][..],
            &["--verify", "--json", "--theme", "dawn"][..],
        ] {
            let mut args: Vec<&'static str> = vec!["--no-cache"];
            args.extend(extra);
            args.extend([SHOT_FILE, "-o", SHOT_OUTPUT]);
            let args: &'static [&'static str] = Box::leak(args.into_boxed_slice());
            cases.push(with_files(args, files, &[SHOT_OUTPUT]));
        }
    }
    let mut bad: Vec<&'static [u8]> = SHOT_BAD_SOURCES.to_vec();
    bad.extend(shot_limit_sources());
    bad.push(SHOT_NOT_UTF8);
    for source in bad {
        let files: &'static [(&'static str, &'static [u8])] =
            Box::leak(Box::new([(SHOT_FILE, source)]));
        cases.push(with_files(
            &["--no-cache", SHOT_FILE, "-o", SHOT_OUTPUT],
            files,
            &[SHOT_OUTPUT],
        ));
    }
    cases
}

const SHOT_SOURCE_FILES: &[(&str, &[u8])] = &[(SHOT_FILE, SHOT_QUERY)];

const SHOT_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&["--help", "--bogus"]),
    args(&["--bogus", "--help"]),
    args(&["--theme", "midnight", "-h"]),
    args(&[]),
    args(&["-o"]),
    args(&["-o", "a.svg"]),
    args(&[SHOT_FILE]),
    args(&[SHOT_FILE, "-o"]),
    args(&["-o", "a.svg", "-o", "b.svg", SHOT_FILE]),
    args(&["--theme"]),
    args(&["--theme", "midnight", SHOT_FILE, "-o", "x.svg"]),
    args(&["--dpi"]),
    args(&["--dpi", "0", SHOT_FILE, "-o", "x.svg"]),
    args(&["--dpi", "5", SHOT_FILE, "-o", "x.svg"]),
    args(&["--dpi", "-1", SHOT_FILE, "-o", "x.svg"]),
    args(&["--dpi", "x", SHOT_FILE, "-o", "x.svg"]),
    args(&["--dpi", "", SHOT_FILE, "-o", "x.svg"]),
    args(&["--title"]),
    args(&["--store"]),
    args(&["--store", "s", "--no-cache", SHOT_FILE, "-o", "x.svg"]),
    args(&["--no-cache", "--store", "s", SHOT_FILE, "-o", "x.svg"]),
    args(&["--bogus", SHOT_FILE]),
    args(&["-x"]),
    args(&["-"]),
    args(&[SHOT_FILE, "other.ves", "-o", "x.svg"]),
    args(&["missing.ves", "-o", "x.svg"]),
    args(&["--no-cache", "missing.ves", "-o", "x.svg"]),
    args(&["--no-cache", ".", "-o", "x.svg"]),
    args(&["--no-cache", "", "-o", "x.svg"]),
    with_files(
        &["--no-cache", SHOT_FILE, "-o", "x.png.txt"],
        SHOT_SOURCE_FILES,
        &["x.png.txt"],
    ),
    with_files(
        &["--no-cache", SHOT_FILE, "-o", "x"],
        SHOT_SOURCE_FILES,
        &["x"],
    ),
    with_files(
        &["--no-cache", SHOT_FILE, "-o", ".svg"],
        SHOT_SOURCE_FILES,
        &[".svg"],
    ),
    with_files(
        &["--no-cache", SHOT_FILE, "-o", "x.SVG"],
        SHOT_SOURCE_FILES,
        &["x.SVG"],
    ),
    with_files(
        &["--no-cache", SHOT_FILE, "-o", "x.svg/"],
        SHOT_SOURCE_FILES,
        &["x.svg"],
    ),
    with_files(
        &["--no-cache", SHOT_FILE, "-o", "missing/dir/x.svg"],
        SHOT_SOURCE_FILES,
        &[],
    ),
    with_files(
        &["--no-cache", SHOT_FILE, "-o", "x.svg", "--theme", "dawn"],
        SHOT_SOURCE_FILES,
        &["x.svg"],
    ),
    with_files(
        &["-o", "x.svg", "--no-cache", "--embed-font", SHOT_FILE],
        SHOT_SOURCE_FILES,
        &["x.svg"],
    ),
    with_files(
        &["--no-cache", "--output", "x.svg", SHOT_FILE, "--dpi", "3"],
        SHOT_SOURCE_FILES,
        &["x.svg"],
    ),
    with_files(
        &["--no-cache", "--title", "", SHOT_FILE, "-o", "x.svg"],
        SHOT_SOURCE_FILES,
        &["x.svg"],
    ),
    with_files(
        &[
            "--no-cache",
            "--title",
            "t",
            "--title",
            "u",
            SHOT_FILE,
            "-o",
            "x.svg",
        ],
        SHOT_SOURCE_FILES,
        &["x.svg"],
    ),
    with_files(
        &[
            "--no-cache",
            "--theme",
            "dusk",
            "--theme",
            "dawn",
            SHOT_FILE,
            "-o",
            "x.svg",
        ],
        SHOT_SOURCE_FILES,
        &["x.svg"],
    ),
    with_files(
        &["--no-cache", "dir/a.ves", "-o", "x.svg"],
        &[("dir/a.ves", SHOT_QUERY)],
        &["x.svg"],
    ),
    with_files(
        &["--no-cache", "dir/", "-o", "x.svg"],
        &[("dir/a.ves", SHOT_QUERY)],
        &["x.svg"],
    ),
];

// The cases of `vesper publish` that end before the solution, audit, proof, attestation and CAS gates (#7073); manifests, sources and baseline interfaces (fixtures/publish, written by the shipped compiler) are constants.
const M_V101: &[u8] = b"[package]\nname = \"@test/package\"\nversion = \"1.0.1\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = []\nforbid_unsafe_ffi = true\n";
const M_V110: &[u8] = b"[package]\nname = \"@test/package\"\nversion = \"1.1.0\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = []\nforbid_unsafe_ffi = true\n";
const M_V200: &[u8] = b"[package]\nname = \"@test/package\"\nversion = \"2.0.0\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = []\nforbid_unsafe_ffi = true\n";
const M_V100: &[u8] = b"[package]\nname = \"@test/package\"\nversion = \"1.0.0\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = []\nforbid_unsafe_ffi = true\n";
const M_RC: &[u8] = b"[package]\nname = \"@test/package\"\nversion = \"1.1.0-rc.1\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = []\nforbid_unsafe_ffi = true\n";
const M_CEIL_FAIL: &[u8] = b"[package]\nname = \"@test/package\"\nversion = \"1.0.1\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = [\"Fail[ArithOverflow]\"]\nforbid_unsafe_ffi = true\n";
const M_CEIL_FFI: &[u8] = b"[package]\nname = \"@test/package\"\nversion = \"1.0.1\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = [\"Ffi[LibA]\"]\nforbid_unsafe_ffi = true\n";
const M_OPEN_FFI: &[u8] = b"[package]\nname = \"@test/package\"\nversion = \"1.0.1\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = [\"Ffi[LibA]\"]\nforbid_unsafe_ffi = false\n";
const M_BAD_NAME: &[u8] = b"[package]\nname = \"plain\"\nversion = \"1.0.1\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = []\nforbid_unsafe_ffi = true\n";
const M_BAD_CEIL: &[u8] = b"[package]\nname = \"@test/package\"\nversion = \"1.0.1\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = [\"Warp\"]\nforbid_unsafe_ffi = true\n";
const M_SYNTAX: &[u8] = b"[package\nname = 1\n";
const M_EMPTY: &[u8] = b"";
const M_MISSING_FIELD: &[u8] = b"[package]\nname = \"@test/package\"\n";
const M_BADUTF8: &[u8] = b"[package]\nname = \"@test/package\"\n# \xff\xfe\n";
const S_BASE: &[u8] = b"fn answer() -> i64 { 42 }\n";
const S_MINOR: &[u8] = b"fn answer() -> i64 { 42 }\nfn extra() -> i64 { 1 }\n";
const S_MAJOR: &[u8] = b"fn answer() -> i32 { 42 }\n";
const S_SYNTAX: &[u8] = b"fn answer( -> i64 { 42 }\n";
const S_TYPE: &[u8] = b"fn answer() -> i64 { true }\n";
const S_FAIL: &[u8] = b"fn oops(x: i64) -> i64 eff [Fail[ArithOverflow]] {\n    x\n}\n";
const S_FFI: &[u8] = b"effect Ffi[L] { fn call() -> i64; }\nstruct LibA {}\nfn foreign() -> i64 eff [Ffi[LibA]] { 1 }\n";
const S_UNSAFE: &[u8] =
    b"effect UnsafeFfi { fn call() -> i64; }\nfn unsafe_foreign() -> i64 eff [UnsafeFfi] { 1 }\n";
const S_BADUTF8: &[u8] = b"fn answer() -> i64 { 42 } // \xff\xfe\n";
const BASE_VHIR: &[u8] = include_bytes!("fixtures/publish/base.vhir");
const MINOR_VHIR: &[u8] = include_bytes!("fixtures/publish/minor.vhir");
const MAJOR_VHIR: &[u8] = include_bytes!("fixtures/publish/major.vhir");
const B_EMPTY: &[u8] = b"";
const B_BRACE: &[u8] = b"{";
const B_LIST: &[u8] = b"[]";
const B_NO_EXPORTS: &[u8] = b"{\"schema_version\": 1, \"semantics_version\": 2}";
const B_BAD_SCHEMA: &[u8] =
    b"{\"schema_version\": \"one\", \"semantics_version\": 2, \"exports\": {}}";
const B_TRAILING: &[u8] = b"{\"schema_version\": 1, \"semantics_version\": 2, \"exports\": {}} x";

// The solution, SBOM and audit gates (#7073).
const L_OK: &[u8] = b"{\"schema_version\":1,\"roots\":[{\"name\":\"@test/package\",\"version\":\"^1\"}],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.0.1\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{}}}],\"system_packages\":[]}";
const L_DEP: &[u8] = b"{\"schema_version\":1,\"roots\":[{\"name\":\"@test/package\",\"version\":\"^1\"}],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.0.1\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{\"@test/dep\":{\"version\":\"^1.0\"}}}},{\"manifest\":{\"package\":{\"name\":\"@test/dep\",\"version\":\"1.2.0\",\"edition\":\"2026\",\"license\":\"MIT\",\"capability_ceiling\":[]},\"dependencies\":{}}}],\"system_packages\":[]}";
const L_DEP_NOLICENSE: &[u8] = b"{\"schema_version\":1,\"roots\":[{\"name\":\"@test/package\",\"version\":\"^1\"}],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.0.1\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{\"@test/dep\":{\"version\":\"^1.0\"}}}},{\"manifest\":{\"package\":{\"name\":\"@test/dep\",\"version\":\"1.2.0\",\"edition\":\"2026\",\"license\":null,\"capability_ceiling\":[]},\"dependencies\":{}}}],\"system_packages\":[]}";
const L_STALE: &[u8] = b"{\"schema_version\":1,\"roots\":[{\"name\":\"@test/package\",\"version\":\"^1\"}],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.0.0\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{}}}],\"system_packages\":[]}";
const L_STALE_MANIFEST: &[u8] = b"{\"schema_version\":1,\"roots\":[{\"name\":\"@test/package\",\"version\":\"^1\"}],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.0.1\",\"edition\":\"2026\",\"license\":\"MIT\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{}}}],\"system_packages\":[]}";
const L_OTHER_ROOT: &[u8] = b"{\"schema_version\":1,\"roots\":[{\"name\":\"@test/other\",\"version\":\"^1\"}],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@test/other\",\"version\":\"1.0.0\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{}}},{\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.0.1\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{}}}],\"system_packages\":[]}";
const L_MISSING_DEP: &[u8] = b"{\"schema_version\":1,\"roots\":[{\"name\":\"@test/package\",\"version\":\"^1\"}],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.0.1\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{\"@test/dep\":{\"version\":\"^1.0\"}}}}],\"system_packages\":[]}";
const L_NO_ROOTS: &[u8] = b"{\"schema_version\":1,\"roots\":[],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.0.1\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{}}}],\"system_packages\":[]}";
const L_UNUSED: &[u8] = b"{\"schema_version\":1,\"roots\":[{\"name\":\"@test/package\",\"version\":\"^1\"}],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.0.1\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{}}},{\"manifest\":{\"package\":{\"name\":\"@test/spare\",\"version\":\"2.0.0\",\"edition\":\"2026\",\"license\":\"MIT\",\"capability_ceiling\":[]},\"dependencies\":{}}}],\"system_packages\":[]}";
const L_SYNTAX: &[u8] = b"{";
const L_EMPTY: &[u8] = b"";
const L_FIELD: &[u8] = b"{\"schema_version\":\"one\"}";
const L_TRAILING: &[u8] = b"{\"schema_version\":1,\"roots\":[{\"name\":\"@test/package\",\"version\":\"^1\"}],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.0.1\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{}}}],\"system_packages\":[]} x";
const L_SPACED: &[u8] = b"{ \"schema_version\" : 1 , \"roots\" : [ {\"name\":\"@test/package\",\"version\":\"^1\"} ] , \"packages\" : [ {\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.0.1\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{}}} ] , \"system_packages\" : [ ] }\n";
const M_DEP: &[u8] = b"[package]\nname = \"@test/package\"\nversion = \"1.0.1\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = []\nforbid_unsafe_ffi = true\n\n[dependencies.\"@test/dep\"]\nversion = \"^1.0\"\n";
const ADV_CLEAN: &[u8] =
    b"{\"schema_version\":1,\"catalog_id\":\"empty\",\"advisories\":[],\"native_licenses\":[]}";
const ADV_VULN: &[u8] = b"{\"schema_version\":1,\"catalog_id\":\"vuln\",\"advisories\":[{\"id\":\"LOCAL-1\",\"package\":{\"ecosystem\":\"vesper\",\"name\":\"@test/dep\"},\"affected\":[{\"introduced\":\"1.0.0\",\"fixed\":\"1.5.0\",\"include_prerelease\":true}],\"severity\":\"high\",\"summary\":\"a \\\"local\\\" advisory\"}],\"native_licenses\":[]}";
const ADV_FIXED: &[u8] = b"{\"schema_version\":1,\"catalog_id\":\"fixed\",\"advisories\":[{\"id\":\"LOCAL-2\",\"package\":{\"ecosystem\":\"vesper\",\"name\":\"@test/dep\"},\"affected\":[{\"introduced\":\"1.0.0\",\"fixed\":\"1.2.0\",\"include_prerelease\":false}],\"severity\":\"critical\",\"summary\":\"fixed\"}],\"native_licenses\":[]}";
const ADV_BAD: &[u8] = b"{";
const ADV_FIELD: &[u8] = b"{\"schema_version\":1,\"catalog_id\":2}";
const POL_OK: &[u8] = b"{\"schema_version\":1,\"minimum_severity\":\"low\",\"allowed_licenses\":[\"Apache-2.0\",\"MIT\"]}";
const POL_DENY: &[u8] =
    b"{\"schema_version\":1,\"minimum_severity\":\"low\",\"allowed_licenses\":[\"Apache-2.0\"]}";
const POL_HIGH: &[u8] = b"{\"schema_version\":1,\"minimum_severity\":\"critical\",\"allowed_licenses\":[\"Apache-2.0\",\"MIT\"]}";
const POL_BAD: &[u8] = b"{";
const POL_FIELD: &[u8] = b"{\"schema_version\":1,\"minimum_severity\":\"low\"}";

// The proof and attestation gates (#7073).
const M_ATT: &[u8] = b"[package]\nname = \"@test/package\"\nversion = \"1.2.3+source\"\nedition = \"2026\"\nlicense = \"Apache-2.0\"\ncapability_ceiling = []\nforbid_unsafe_ffi = true\n";
const L_ATT: &[u8] = b"{\"schema_version\":1,\"roots\":[{\"name\":\"@test/package\",\"version\":\"^1\"}],\"packages\":[{\"manifest\":{\"package\":{\"name\":\"@test/package\",\"version\":\"1.2.3+source\",\"edition\":\"2026\",\"license\":\"Apache-2.0\",\"capability_ceiling\":[],\"forbid_unsafe_ffi\":true},\"dependencies\":{}}}],\"system_packages\":[]}";
const S_OTHER: &[u8] = b"fn answer() -> i64 { 43 }\n";
const J_BRACE: &[u8] = b"{";
const J_FIELD: &[u8] = b"{\"schema_version\":1}";
const A_IDENTITY: &[u8] = include_bytes!("fixtures/attest/identity.json");
const A_IDENTITY_OTHER: &[u8] = include_bytes!("fixtures/attest/identity-other.json");
const A_IDENTITY_TREE: &[u8] = include_bytes!("fixtures/attest/identity-tree.json");
const A_POLICY: &[u8] = include_bytes!("fixtures/attest/policy.json");
const A_POLICY_REVOKED: &[u8] = include_bytes!("fixtures/attest/policy-revoked.json");
const A_POLICY_THREE: &[u8] = include_bytes!("fixtures/attest/policy-three.json");
const A_BUNDLE: &[u8] = include_bytes!("fixtures/attest/bundle.json");
const A_BUNDLE_TAMPERED: &[u8] = include_bytes!("fixtures/attest/bundle-tampered.json");
const A_ARTIFACT: &[u8] = include_bytes!("fixtures/attest/artifact.bin");

const PUBLISH_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&["main.ves", "--help"]),
    args(&[]),
    args(&["--nope"]),
    args(&["a.ves", "b.ves", "--initial"]),
    args(&["main.ves"]),
    args(&["main.ves", "--initial", "--baseline", "x.vhir"]),
    args(&["main.ves", "--initial", "--old-version", "1.0.0"]),
    args(&["main.ves", "--baseline", "x.vhir"]),
    args(&["main.ves", "--old-version", "1.0.0"]),
    args(&["main.ves", "--initial", "--advisories", "a.json"]),
    args(&["main.ves", "--initial", "--audit-policy", "p.json"]),
    args(&[
        "main.ves",
        "--initial",
        "--advisories",
        "a.json",
        "--audit-policy",
        "p.json",
    ]),
    args(&["main.ves", "--initial", "--olean-root", "x"]),
    args(&["main.ves", "--initial", "--olean-module", "M"]),
    args(&["main.ves", "--initial", "--theorem", "M.t"]),
    args(&[
        "main.ves",
        "--initial",
        "--olean-root",
        "x",
        "--olean-module",
        "M",
    ]),
    args(&["main.ves", "--initial", "--expected", "e.json"]),
    args(&[
        "main.ves",
        "--initial",
        "--expected",
        "e.json",
        "--policy",
        "p.json",
    ]),
    args(&["main.ves", "--initial", "--artifact", "a.bin"]),
    args(&["main.ves", "--initial", "--at", "5"]),
    args(&["main.ves", "--initial", "--manifest"]),
    args(&["main.ves", "--initial", "--baseline"]),
    args(&["main.ves", "--initial", "--old-version"]),
    args(&["main.ves", "--initial", "--solution"]),
    args(&["main.ves", "--initial", "--advisories"]),
    args(&["main.ves", "--initial", "--audit-policy"]),
    args(&["main.ves", "--initial", "--olean-root"]),
    args(&["main.ves", "--initial", "--olean-module"]),
    args(&["main.ves", "--initial", "--theorem"]),
    args(&["main.ves", "--initial", "--allow-axiom"]),
    args(&["main.ves", "--initial", "--lean"]),
    args(&["main.ves", "--initial", "--timeout"]),
    args(&["main.ves", "--initial", "--expected"]),
    args(&["main.ves", "--initial", "--policy"]),
    args(&["main.ves", "--initial", "--bundle"]),
    args(&["main.ves", "--initial", "--artifact"]),
    args(&["main.ves", "--initial", "--at"]),
    args(&["main.ves", "--initial", "--store"]),
    args(&["main.ves", "--initial", "-o"]),
    args(&[
        "main.ves",
        "--initial",
        "--manifest",
        "a",
        "--manifest",
        "b",
    ]),
    args(&["main.ves", "--initial", "--manifest", "a", "--manifest"]),
    args(&["main.ves", "--baseline", "a", "--baseline", "b"]),
    args(&["main.ves", "--old-version", "1", "--old-version", "2"]),
    args(&["main.ves", "--solution", "a", "--solution", "b"]),
    args(&["main.ves", "--advisories", "a", "--advisories", "b"]),
    args(&["main.ves", "--audit-policy", "a", "--audit-policy", "b"]),
    args(&["main.ves", "--olean-root", "a", "--olean-root", "b"]),
    args(&["main.ves", "--olean-root", "a", "--olean-root"]),
    args(&["main.ves", "--olean-module", "a", "--olean-module", "b"]),
    args(&["main.ves", "--lean", "a", "--lean", "b"]),
    args(&["main.ves", "--timeout", "5", "--timeout", "6"]),
    args(&["main.ves", "--timeout", "5", "--timeout"]),
    args(&["main.ves", "--expected", "a", "--expected", "b"]),
    args(&["main.ves", "--policy", "a", "--policy", "b"]),
    args(&["main.ves", "--bundle", "a", "--bundle", "b"]),
    args(&["main.ves", "--artifact", "a", "--artifact", "b"]),
    args(&["main.ves", "--at", "1", "--at", "2"]),
    args(&["main.ves", "--at", "1", "--at"]),
    args(&["main.ves", "--store", "a", "--store", "b"]),
    args(&["main.ves", "--store", "a", "--store"]),
    args(&["main.ves", "-o", "a", "-o", "b"]),
    args(&["main.ves", "-o", "a", "-o"]),
    args(&["main.ves", "--initial", "--timeout", "abc"]),
    args(&["main.ves", "--initial", "--timeout", "0"]),
    args(&["main.ves", "--initial", "--timeout", "301"]),
    args(&["main.ves", "--initial", "--timeout", "-1"]),
    args(&["main.ves", "--initial", "--timeout", "+5"]),
    args(&["main.ves", "--initial", "--timeout", "300"]),
    args(&[
        "main.ves",
        "--initial",
        "--timeout",
        "99999999999999999999999",
    ]),
    args(&["main.ves", "--initial", "--at", "abc"]),
    args(&["main.ves", "--initial", "--at", "-3"]),
    args(&["main.ves", "--initial", "--at", "99999999999999999999999"]),
    args(&["main.ves", "--initial", "--allow-axiom", "sorryAx"]),
    args(&[
        "main.ves",
        "--initial",
        "--allow-axiom",
        "Lean.ofReduceBool",
    ]),
    args(&[
        "main.ves",
        "--initial",
        "--allow-axiom",
        "Lean.trustCompiler",
    ]),
    args(&["main.ves", "--initial", "--allow-axiom", "Foo._native.bar"]),
    args(&["main.ves", "--initial", "--allow-axiom", "_native"]),
    args(&["main.ves", "--initial", "--allow-axiom", "A._native"]),
    args(&["main.ves", "--initial", "--allow-axiom", "A._nativeX.b"]),
    args(&["main.ves", "--initial", "--allow-axiom", "propext"]),
    args(&["main.ves", "-x"]),
    args(&["main.ves", "-"]),
    args(&["main.ves", "--initial", "--json", "--bogus"]),
    args(&[
        "main.ves",
        "--initial",
        "--json",
        "--manifest",
        "absent.toml",
    ]),
    args(&["--initial", "--help"]),
    args(&["--initial", "--bogus", "--help"]),
    args(&["main.ves", "--initial"]),
    args(&["main.ves", "--initial", "--manifest", "absent.toml"]),
    with_files(&["main.ves", "--initial"], &[("Loom.toml", M_V101)], &[]),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_V101)],
        &[],
    ),
    with_files(&["main.ves", "--initial"], &[("Loom.toml", M_SYNTAX)], &[]),
    with_files(&["main.ves", "--initial"], &[("Loom.toml", M_EMPTY)], &[]),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_MISSING_FIELD)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_BAD_NAME)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_BAD_CEIL)],
        &[],
    ),
    with_files(&["main.ves", "--initial"], &[("Loom.toml", M_BADUTF8)], &[]),
    with_files(
        &["main.ves", "--initial", "--manifest", "dir"],
        &[("dir/x", M_EMPTY)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_V101), ("main.ves", S_BADUTF8)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--manifest", "alt/Pkg.toml"],
        &[("alt/Pkg.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_V101), ("main.ves", S_SYNTAX)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_V101), ("main.ves", S_SYNTAX)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_V101), ("main.ves", S_TYPE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_V101), ("main.ves", S_TYPE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_V101), ("main.ves", S_FAIL)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_V101), ("main.ves", S_FAIL)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_CEIL_FAIL), ("main.ves", S_FAIL)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_CEIL_FAIL), ("main.ves", S_FAIL)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_V101), ("main.ves", S_FFI)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_V101), ("main.ves", S_FFI)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_V101), ("main.ves", S_UNSAFE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_CEIL_FFI), ("main.ves", S_FFI)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_CEIL_FFI), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_CEIL_FFI), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_OPEN_FFI), ("main.ves", S_FFI)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_OPEN_FFI), ("main.ves", S_FFI)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_V101), ("main.ves", S_MINOR)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_V200), ("main.ves", S_MAJOR)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--json"],
        &[("Loom.toml", M_CEIL_FAIL), ("main.ves", S_FAIL)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "-o", "receipt.json"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &["receipt.json"],
    ),
    with_files(
        &["main.ves", "--initial", "--json", "-o", "receipt.json"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &["receipt.json"],
    ),
    with_files(
        &["--initial", "--manifest", "Loom.toml", "main.ves", "--json"],
        &[("Loom.toml", M_RC), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V110),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V110),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V200),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V200),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V100),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V100),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.1.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.1.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_RC),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_RC),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0-rc.1",
        ],
        &[
            ("Loom.toml", M_V100),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0-rc.1",
            "--json",
        ],
        &[
            ("Loom.toml", M_V100),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_MINOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_MAJOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", MINOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", MAJOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_MINOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_MAJOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", MINOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", MAJOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V110),
            ("main.ves", S_MINOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V110),
            ("main.ves", S_MAJOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V110),
            ("main.ves", S_BASE),
            ("old.vhir", MINOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V110),
            ("main.ves", S_BASE),
            ("old.vhir", MAJOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V110),
            ("main.ves", S_MINOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V110),
            ("main.ves", S_MAJOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V110),
            ("main.ves", S_BASE),
            ("old.vhir", MINOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V110),
            ("main.ves", S_BASE),
            ("old.vhir", MAJOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V200),
            ("main.ves", S_MINOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V200),
            ("main.ves", S_MAJOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V200),
            ("main.ves", S_BASE),
            ("old.vhir", MINOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V200),
            ("main.ves", S_BASE),
            ("old.vhir", MAJOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V200),
            ("main.ves", S_MINOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V200),
            ("main.ves", S_MAJOR),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V200),
            ("main.ves", S_BASE),
            ("old.vhir", MINOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--json",
        ],
        &[
            ("Loom.toml", M_V200),
            ("main.ves", S_BASE),
            ("old.vhir", MAJOR_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "not.a.version",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "not.a.version",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "-o",
            "receipt.json",
        ],
        &[
            ("Loom.toml", M_V110),
            ("main.ves", S_MINOR),
            ("old.vhir", BASE_VHIR),
        ],
        &["receipt.json"],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "absent.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", B_EMPTY),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", B_BRACE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", B_LIST),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", B_NO_EXPORTS),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", B_BAD_SCHEMA),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", B_TRAILING),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--baseline", "dir", "--old-version", "1.0.0"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("dir/x", B_EMPTY),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_OK),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_SPACED),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_UNUSED),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_STALE),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_STALE_MANIFEST),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_OTHER_ROOT),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_MISSING_DEP),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_MISSING_DEP),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_NO_ROOTS),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_SYNTAX),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_EMPTY),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_FIELD),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_TRAILING),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_OK),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_SPACED),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_UNUSED),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_STALE),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_STALE_MANIFEST),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_OTHER_ROOT),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_MISSING_DEP),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_MISSING_DEP),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_NO_ROOTS),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_SYNTAX),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_EMPTY),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_FIELD),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_TRAILING),
        ],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--solution", "Loom.lock", "--json"],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "missing.lock",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "-o",
            "receipt.json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_OK),
        ],
        &["receipt.json"],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "-o",
            "receipt.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
        ],
        &["receipt.json"],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--solution",
            "Loom.lock",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
            ("Loom.lock", L_STALE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--baseline",
            "old.vhir",
            "--old-version",
            "1.0.0",
            "--solution",
            "Loom.lock",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("old.vhir", BASE_VHIR),
            ("Loom.lock", L_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_VULN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_FIXED),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_VULN),
            ("policy.json", POL_HIGH),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_DENY),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP_NOLICENSE),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_OK),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_BAD),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_FIELD),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_BAD),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_FIELD),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_STALE),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_VULN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_FIXED),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_VULN),
            ("policy.json", POL_HIGH),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_DENY),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP_NOLICENSE),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_OK),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_BAD),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_FIELD),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_BAD),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_FIELD),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("advisories.json", ADV_CLEAN),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "advisories.json",
            "--audit-policy",
            "policy.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_STALE),
            ("advisories.json", ADV_CLEAN),
            ("policy.json", POL_OK),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "a.json",
            "--audit-policy",
            "p.json",
            "-o",
            "receipt.json",
        ],
        &[
            ("Loom.toml", M_DEP),
            ("main.ves", S_BASE),
            ("Loom.lock", L_DEP),
            ("a.json", ADV_CLEAN),
            ("p.json", POL_OK),
        ],
        &["receipt.json"],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "bad module",
            "--theorem",
            "T",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Lean",
            "--theorem",
            "T",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Lean.Foo",
            "--theorem",
            "T",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Init.Core",
            "--theorem",
            "T",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Std",
            "--theorem",
            "T",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Lake.Build",
            "--theorem",
            "T",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "1x",
            "--theorem",
            "T",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "a..b",
            "--theorem",
            "T",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            ".a",
            "--theorem",
            "T",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "a.",
            "--theorem",
            "T",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Release.Proof",
            "--theorem",
            "bad name",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Release.Proof",
            "--theorem",
            "T",
            "--theorem",
            "x.",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Release.Proof",
            "--theorem",
            "T",
            "--allow-axiom",
            "bad axiom",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Release.Proof",
            "--theorem",
            "T",
            "--allow-axiom",
            "Classical.choice",
            "--allow-axiom",
            "1x",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "bad module",
            "--theorem",
            "T",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Lean",
            "--theorem",
            "T",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Lean.Foo",
            "--theorem",
            "T",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Init.Core",
            "--theorem",
            "T",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Std",
            "--theorem",
            "T",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Lake.Build",
            "--theorem",
            "T",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "1x",
            "--theorem",
            "T",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "a..b",
            "--theorem",
            "T",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            ".a",
            "--theorem",
            "T",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "a.",
            "--theorem",
            "T",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Release.Proof",
            "--theorem",
            "bad name",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Release.Proof",
            "--theorem",
            "T",
            "--theorem",
            "x.",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Release.Proof",
            "--theorem",
            "T",
            "--allow-axiom",
            "bad axiom",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Release.Proof",
            "--theorem",
            "T",
            "--allow-axiom",
            "Classical.choice",
            "--allow-axiom",
            "1x",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--olean-root",
            "lean",
            "--olean-module",
            "Lean.Foo",
            "--theorem",
            "T",
            "--solution",
            "Loom.lock",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("Loom.lock", L_STALE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--artifact",
            "artifact.bin",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
            ("artifact.bin", A_ARTIFACT),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--artifact",
            "main.ves",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--artifact",
            "missing.bin",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--artifact",
            "artifact.bin",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY_TREE),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
            ("artifact.bin", A_ARTIFACT),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY_OTHER),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY_TREE),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY_REVOKED),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY_THREE),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE_TAMPERED),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_OTHER),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", J_BRACE),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", J_BRACE),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", J_BRACE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", J_FIELD),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "sub/main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("sub/main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "we:ird.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("we:ird.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "5",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "5000",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "a.json",
            "--audit-policy",
            "p.json",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("Loom.lock", L_ATT),
            ("a.json", ADV_CLEAN),
            ("p.json", POL_OK),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
            "--artifact",
            "artifact.bin",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
            ("artifact.bin", A_ARTIFACT),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
            "--artifact",
            "main.ves",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
            "--artifact",
            "missing.bin",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
            "--artifact",
            "artifact.bin",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY_TREE),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
            ("artifact.bin", A_ARTIFACT),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY_OTHER),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY_TREE),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY_REVOKED),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY_THREE),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE_TAMPERED),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_OTHER),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_V101),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", J_BRACE),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", J_BRACE),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", J_BRACE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", J_FIELD),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "sub/main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("sub/main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "we:ird.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("we:ird.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "5",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "5000",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--solution",
            "Loom.lock",
            "--advisories",
            "a.json",
            "--audit-policy",
            "p.json",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("Loom.lock", L_ATT),
            ("a.json", ADV_CLEAN),
            ("p.json", POL_OK),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "-o",
            "receipt.json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &["receipt.json"],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "-o",
            "receipt.json",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &["receipt.json"],
    ),
    with_files(
        &["main.ves", "--initial", "--store", "cas"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--store", "deep/er/cas"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--store",
            "cas",
            "-o",
            "receipt.json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &["receipt.json"],
    ),
    after(
        &[&["main.ves", "--initial", "--store", "cas"]],
        &["main.ves", "--initial", "--store", "cas"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--store", "main.ves"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--store", "Loom.toml/cas"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--store",
            "cas",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--store",
            "cas",
            "--theorem",
            "bad name",
            "--olean-root",
            "lean",
            "--olean-module",
            "Release.Proof",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--store", "cas", "--json"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--store", "deep/er/cas", "--json"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--store",
            "cas",
            "-o",
            "receipt.json",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &["receipt.json"],
    ),
    after(
        &[&["main.ves", "--initial", "--store", "cas"]],
        &["main.ves", "--initial", "--store", "cas", "--json"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--store", "main.ves", "--json"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--store",
            "Loom.toml/cas",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--store",
            "cas",
            "--expected",
            "identity.json",
            "--policy",
            "policy.json",
            "--bundle",
            "bundle.json",
            "--at",
            "150",
            "--json",
        ],
        &[
            ("Loom.toml", M_ATT),
            ("main.ves", S_BASE),
            ("identity.json", A_IDENTITY),
            ("policy.json", A_POLICY),
            ("bundle.json", A_BUNDLE),
        ],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--store",
            "cas",
            "--theorem",
            "bad name",
            "--olean-root",
            "lean",
            "--olean-module",
            "Release.Proof",
            "--json",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &[
            "main.ves",
            "--initial",
            "--store",
            "cas",
            "--store",
            "other",
        ],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--initial", "--store"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
    with_files(
        &["main.ves", "--store", "cas"],
        &[("Loom.toml", M_V101), ("main.ves", S_BASE)],
        &[],
    ),
];

const MIGRATE_HEADER: &[u8] = b"#include <stdint.h>\n#include <stddef.h>\n\ntypedef struct Pair { uint32_t a; uint32_t b; } Pair;\nenum Mode { MODE_A = 1, MODE_B = 2 };\nint32_t sum(const int32_t *values, size_t count);\nuint32_t pair_total(const Pair *p);\nvoid fill(uint8_t *buf, size_t len);\n";
const MIGRATE_ARTIFACT: &[u8] = b"migrate artifact bytes\n";
const MIGRATE_OUTPUTS: &[&str] = &["out/lib.ves", "out/lib.migrate.txt", "out/lib.vsys"];
const MIGRATE_FILES: &[(&str, &[u8])] =
    &[("in/lib.h", MIGRATE_HEADER), ("lib.a", MIGRATE_ARTIFACT)];

const MIGRATE_CASES: &[Case] = &[
    args(&["--help"]),
    args(&["-h"]),
    args(&[]),
    args(&["--source"]),
    args(&["--source", "x.h"]),
    args(&["-o", "out"]),
    args(&["--bogus"]),
    args(&["--source", "x.h", "-o", "out", "--target", "riscv64"]),
    args(&["--source", "x.h", "-o", "out", "--link", "weird"]),
    args(&["--source", "missing.h", "-o", "out"]),
    with_files(
        &["--source", "in/lib.txt", "-o", "out"],
        &[("in/lib.txt", b"x")],
        &[],
    ),
    with_files(
        &["--source", "in/lib.h", "-o", "out"],
        MIGRATE_FILES,
        MIGRATE_OUTPUTS,
    ),
    with_files(
        &["--source", "in/lib.h", "-o", "out", "--artifact", "lib.a"],
        MIGRATE_FILES,
        MIGRATE_OUTPUTS,
    ),
    with_files(
        &[
            "--source",
            "in/lib.h",
            "-o",
            "out",
            "--artifact",
            "lib.a",
            "--library",
            "Custom",
            "--link",
            "dynamic",
            "--link-name",
            "custom",
            "--pkg-config",
            "custom >= 1",
            "--target",
            "aarch64-apple-darwin",
        ],
        MIGRATE_FILES,
        MIGRATE_OUTPUTS,
    ),
    with_files(
        &[
            "--source",
            "in/lib.h",
            "-o",
            "out",
            "--artifact",
            "absent.a",
        ],
        MIGRATE_FILES,
        MIGRATE_OUTPUTS,
    ),
    with_files(
        &[
            "--source",
            "in/lib.h",
            "-o",
            "out",
            "--artifact",
            "lib.a",
            "--link-name",
            "-lt --evil",
        ],
        MIGRATE_FILES,
        MIGRATE_OUTPUTS,
    ),
    with_files(
        &[
            "--source",
            "in/lib.h",
            "-o",
            "out",
            "--artifact",
            "lib.a",
            "--pkg-config",
            "lib ^1.2.3",
        ],
        MIGRATE_FILES,
        MIGRATE_OUTPUTS,
    ),
    with_files(
        &[
            "--source",
            "in/lib.h",
            "-o",
            "out",
            "--artifact",
            "lib.a",
            "--pkg-config",
            "lib ~1.2",
        ],
        MIGRATE_FILES,
        MIGRATE_OUTPUTS,
    ),
    with_files(
        &[
            "--source",
            "in/lib.h",
            "-o",
            "out",
            "--artifact",
            "lib.a",
            "--pkg-config",
            "lib =1.2.99999999999",
        ],
        MIGRATE_FILES,
        MIGRATE_OUTPUTS,
    ),
    with_files(
        &[
            "--source",
            "in/bad name.h",
            "-o",
            "out",
            "--artifact",
            "lib.a",
        ],
        &[
            ("in/bad name.h", MIGRATE_HEADER),
            ("lib.a", MIGRATE_ARTIFACT),
        ],
        MIGRATE_OUTPUTS,
    ),
    with_files(
        &[
            "--source",
            "in/lib.h",
            "-o",
            "out",
            "--artifact",
            "lib.a",
            "--library",
            "Two Words",
        ],
        MIGRATE_FILES,
        MIGRATE_OUTPUTS,
    ),
];

/// One case per C header under `tests/fixtures/migrate/`, each lifted with an
/// artifact so the report, the declarations and the `.vsys` are all compared.
fn migrate_generated() -> Vec<Case> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/migrate");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n.ends_with(".h"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut cases = vec![];
    for name in names {
        let header: &'static [u8] =
            Box::leak(fs::read(dir.join(&name)).unwrap().into_boxed_slice());
        let stem = name.trim_end_matches(".h").to_string();
        let input: &'static str = Box::leak(format!("in/{name}").into_boxed_str());
        let outputs: &'static [&'static str] = Box::leak(Box::new([
            &*Box::leak(format!("out/{stem}.ves").into_boxed_str()),
            &*Box::leak(format!("out/{stem}.migrate.txt").into_boxed_str()),
            &*Box::leak(format!("out/{stem}.vsys").into_boxed_str()),
        ]));
        let files: &'static [(&'static str, &'static [u8])] =
            Box::leak(Box::new([(input, header), ("lib.a", MIGRATE_ARTIFACT)]));
        let args: &'static [&'static str] = Box::leak(Box::new([
            "--source",
            input,
            "-o",
            "out",
            "--artifact",
            "lib.a",
        ]));
        cases.push(with_files(args, files, outputs));
    }
    cases.extend(migrate_rust_cases());
    cases
}

/// The budgets of `Limits::default()` that the cases sit on, and padding sizes.
const MIGRATE_SOURCE_BYTES: usize = 1 << 20;
const MIGRATE_NESTING: usize = 128;
const MIGRATE_ITEMS: usize = 4096;
const MIGRATE_PARAMETERS: usize = 64;
const MIGRATE_FILE_BUDGET: usize = 256;
/// Room kept below or added above a byte budget.
const MIGRATE_SLACK: usize = 16;
/// Ten files of this size pass the per-file budget but not the total.
const MIGRATE_BIG_FILE: usize = 900_000;
const MIGRATE_BIG_FILES: usize = 10;

/// The package name `vesper migrate` takes from a `Cargo.toml`, found the way
/// the outputs of a crate are named (`<name>.ves`); the directory name when no
/// `name = "..."` line says one.
fn migrate_crate_stem(manifest: &[u8], fallback: &str) -> String {
    let text = String::from_utf8_lossy(manifest);
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("name") else {
            continue;
        };
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let value = value.trim();
        let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'');
        if let Some(quote) = quote
            && let Some(end) = value[1..].find(quote)
            && end > 0
        {
            return value[1..1 + end].to_string();
        }
    }
    fallback.to_string()
}

/// Every file below `dir`, as (path relative to `dir` with `/`, bytes).
fn migrate_tree(dir: &Path, prefix: &str, files: &mut Vec<(String, Vec<u8>)>) {
    let mut entries: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().into_string().unwrap();
        let path = entry.path();
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if path.is_dir() {
            migrate_tree(&path, &rel, files);
        } else {
            files.push((rel, fs::read(&path).unwrap()));
        }
    }
}

fn migrate_leak<T>(value: T) -> &'static T {
    Box::leak(Box::new(value))
}

fn migrate_str(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// One lift of `source` (a path inside `files`) with an artifact, reading back
/// the three files named after `stem`.
fn migrate_lift(
    source: &'static str,
    stem: &str,
    mut files: Vec<(&'static str, &'static [u8])>,
) -> Case {
    files.push(("lib.a", MIGRATE_ARTIFACT));
    let outputs: &'static [&'static str] = migrate_leak([
        migrate_str(format!("out/{stem}.ves")),
        migrate_str(format!("out/{stem}.migrate.txt")),
        migrate_str(format!("out/{stem}.vsys")),
    ]);
    let args: &'static [&'static str] =
        migrate_leak(["--source", source, "-o", "out", "--artifact", "lib.a"]);
    let files: &'static [(&'static str, &'static [u8])] = Vec::leak(files);
    with_files(args, files, outputs)
}

fn migrate_bytes(bytes: Vec<u8>) -> &'static [u8] {
    Vec::leak(bytes)
}

/// The Rust readers: every file and crate directory of
/// `tests/fixtures/migrate_rust/` (the sources of the `vesper-migrate` tests
/// and hand-written cases for each refusal, module and manifest rule), and the
/// cases that are too big to keep as files (budgets and nesting).
fn migrate_rust_cases() -> Vec<Case> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/migrate_rust");
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .map(|rd| rd.filter_map(|e| e.ok()).collect())
        .unwrap_or_default();
    entries.sort_by_key(|e| e.file_name());
    let mut cases = vec![];
    for entry in entries {
        let name = entry.file_name().into_string().unwrap();
        let path = entry.path();
        if path.is_dir() {
            let mut tree = vec![];
            migrate_tree(&path, "", &mut tree);
            let manifest = tree
                .iter()
                .find(|(rel, _)| rel == "Cargo.toml")
                .map(|(_, bytes)| bytes.clone())
                .unwrap_or_default();
            let stem = migrate_crate_stem(&manifest, &name);
            let files = tree
                .into_iter()
                .map(|(rel, bytes)| {
                    (
                        migrate_str(format!("in/{name}/{rel}")),
                        migrate_bytes(bytes),
                    )
                })
                .collect();
            cases.push(migrate_lift(
                migrate_str(format!("in/{name}")),
                &stem,
                files,
            ));
        } else if name.ends_with(".rs") {
            let stem = name.trim_end_matches(".rs");
            let input = migrate_str(format!("in/{name}"));
            let bytes = migrate_bytes(fs::read(&path).unwrap());
            cases.push(migrate_lift(input, stem, vec![(input, bytes)]));
        }
    }
    let single = |name: &str, bytes: Vec<u8>| {
        let input = migrate_str(format!("in/{name}"));
        migrate_lift(
            input,
            name.rsplit_once('.').map_or(name, |(stem, _)| stem),
            vec![(input, migrate_bytes(bytes))],
        )
    };
    let nested = |depth: usize| {
        format!(
            "pub fn f() {{ {}{} }}\n",
            "{".repeat(depth),
            "}".repeat(depth)
        )
        .into_bytes()
    };
    let functions = |count: usize| {
        (0..count)
            .map(|i| format!("pub fn f{i}() {{}}\n"))
            .collect::<String>()
            .into_bytes()
    };
    let parameters = |count: usize| {
        let list: Vec<String> = (0..count).map(|i| format!("a{i}: u32")).collect();
        format!("pub fn f({}) {{}}\n", list.join(", ")).into_bytes()
    };
    cases.push(single("limit_nest_128.rs", nested(MIGRATE_NESTING)));
    cases.push(single("limit_nest_129.rs", nested(MIGRATE_NESTING + 1)));
    cases.push(single("limit_items_4096.rs", functions(MIGRATE_ITEMS)));
    cases.push(single("limit_items_4097.rs", functions(MIGRATE_ITEMS + 1)));
    cases.push(single("limit_params_64.rs", parameters(MIGRATE_PARAMETERS)));
    cases.push(single(
        "limit_params_65.rs",
        parameters(MIGRATE_PARAMETERS + 1),
    ));
    let padded = |size: usize| {
        let mut text = b"// ".to_vec();
        text.resize(size, b'x');
        text.extend_from_slice(b"\npub fn f() {}\n");
        text
    };
    cases.push(single(
        "limit_bytes_ok.rs",
        padded(MIGRATE_SOURCE_BYTES - MIGRATE_SLACK),
    ));
    cases.push(single(
        "limit_bytes_over.rs",
        padded(MIGRATE_SOURCE_BYTES + 1),
    ));
    cases.push(single("utf8_bad.rs", b"pub fn f() {}\n// \xff\n".to_vec()));
    cases.push(single("utf8_bad.h", b"int f(void);\n/* \xff */\n".to_vec()));
    cases.push(single("no_extension", b"pub fn f() {}\n".to_vec()));
    // A crate of many small modules: one past the file budget.
    let crate_of = |modules: usize, body: &dyn Fn(usize) -> Vec<u8>| {
        let mut files: Vec<(&'static str, &'static [u8])> = vec![
            (
                "in/many/Cargo.toml",
                b"[package]\nname = \"many\"\n".as_slice(),
            ),
            (
                "in/many/src/lib.rs",
                migrate_bytes(
                    (0..modules)
                        .map(|i| format!("pub mod m{i};\n"))
                        .collect::<String>()
                        .into_bytes(),
                ),
            ),
        ];
        for i in 0..modules {
            files.push((
                migrate_str(format!("in/many/src/m{i}.rs")),
                migrate_bytes(body(i)),
            ));
        }
        migrate_lift("in/many", "many", files)
    };
    let small = |i: usize| format!("pub fn f{i}() {{}}\n").into_bytes();
    cases.push(crate_of(MIGRATE_FILE_BUDGET - 1, &small));
    cases.push(crate_of(MIGRATE_FILE_BUDGET, &small));
    // Together over the total byte budget though each file is within its own.
    cases.push(crate_of(MIGRATE_BIG_FILES, &|i| {
        let mut text = b"// ".to_vec();
        text.resize(MIGRATE_BIG_FILE, b'x');
        text.extend_from_slice(format!("\npub fn f{i}() {{}}\n").as_bytes());
        text
    }));
    cases.push(migrate_lift(
        "in/bad",
        "bad",
        vec![
            (
                "in/bad/Cargo.toml",
                migrate_bytes(b"[package]\nname = \"bad\"\n# \xff\n".to_vec()),
            ),
            ("in/bad/src/lib.rs", b"pub fn f() {}\n".as_slice()),
        ],
    ));
    cases.push(migrate_lift(
        "in/bad",
        "bad",
        vec![
            (
                "in/bad/Cargo.toml",
                b"[package]\nname = \"bad\"\n".as_slice(),
            ),
            (
                "in/bad/src/lib.rs",
                migrate_bytes(b"pub fn f() {}\n// \xff\n".to_vec()),
            ),
        ],
    ));
    cases.push(migrate_lift(
        "in/big",
        "big",
        vec![
            (
                "in/big/Cargo.toml",
                migrate_bytes({
                    let mut text = b"[package]\nname = \"big\"\n".to_vec();
                    text.resize(MIGRATE_SOURCE_BYTES + MIGRATE_SLACK, b'#');
                    text
                }),
            ),
            ("in/big/src/lib.rs", b"pub fn f() {}\n".as_slice()),
        ],
    ));
    cases
}

const TOOLS: &[Tool] = &[
    Tool {
        name: "migrate",
        rust: None,
        package: "vesper-tool-migrate",
        cases: MIGRATE_CASES,
        generated: migrate_generated,
    },
    Tool {
        name: "publish",
        rust: None,
        package: "vesper-tool-publish",
        cases: PUBLISH_CASES,
        generated: no_generated,
    },
    Tool {
        name: "fuzz",
        rust: None,
        package: "vesper-tool-fuzz",
        cases: FUZZ_CASES,
        generated: no_generated,
    },
    Tool {
        name: "refute",
        rust: None,
        package: "vesper-tool-refute",
        cases: REFUTE_CASES,
        generated: no_generated,
    },
    Tool {
        name: "simd",
        rust: None,
        package: "vesper-tool-simd",
        cases: SIMD_CASES,
        generated: no_generated,
    },
    Tool {
        name: "audit",
        rust: None,
        package: "vesper-tool-audit",
        cases: AUDIT_CASES,
        generated: audit_generated,
    },
    Tool {
        name: "traceparent",
        rust: None,
        package: "vesper-tool-traceparent",
        cases: TRACEPARENT_CASES,
        generated: no_generated,
    },
    Tool {
        name: "tee",
        rust: None,
        package: "vesper-tool-tee",
        cases: TEE_CASES,
        generated: no_generated,
    },
    Tool {
        name: "grammar",
        rust: None,
        package: "vesper-tool-grammar",
        cases: GRAMMAR_CASES,
        generated: no_generated,
    },
    Tool {
        name: "json",
        rust: None,
        package: "vesper-tool-json",
        cases: JSON_CASES,
        generated: no_generated,
    },
    Tool {
        name: "semver",
        rust: None,
        package: "vesper-tool-semver",
        cases: SEMVER_CASES,
        generated: no_generated,
    },
    Tool {
        name: "sbom",
        rust: None,
        package: "vesper-tool-sbom",
        cases: SBOM_CASES,
        generated: no_generated,
    },
    Tool {
        name: "cas",
        rust: None,
        package: "vesper-tool-cas",
        cases: CAS_CASES,
        generated: no_generated,
    },
    Tool {
        name: "resolve",
        rust: None,
        package: "vesper-tool-resolve",
        cases: RESOLVE_CASES,
        generated: no_generated,
    },
    Tool {
        name: "shot",
        rust: None,
        package: "vesper-tool-shot",
        cases: SHOT_CASES,
        generated: shot_generated,
    },
    Tool {
        name: "highlight",
        rust: None,
        package: "vesper-tool-highlight",
        cases: HIGHLIGHT_CASES,
        generated: highlight_generated,
    },
    Tool {
        name: "attest",
        rust: None,
        package: "vesper-tool-attest",
        cases: ATTEST_CASES,
        generated: no_generated,
    },
];

/// Where `packages/` is: beside the crate under Cargo, in the runfiles under
/// Bazel.
fn packages() -> PathBuf {
    for base in [
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from("."),
    ] {
        let dir = base.join("packages");
        if dir.is_dir() {
            return without_verbatim_prefix(fs::canonicalize(dir).unwrap());
        }
    }
    panic!("no packages directory beside the test")
}

/// What Windows puts before a canonical path (`\\?\D:\x`); the compiler does
/// not read package paths spelled with it.
const VERBATIM_PREFIX: &str = r"\\?\";

fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    match path
        .to_str()
        .and_then(|text| text.strip_prefix(VERBATIM_PREFIX))
    {
        Some(plain) => PathBuf::from(plain),
        None => path,
    }
}

/// The tools that link `@vesper/crypto`, whose C library the build must be
/// told where to find (see [`crypto_link_dir`]).
const NEEDS_CRYPTO: &[&str] = &["attest", "publish"];

/// The static library of `@vesper/crypto` (`libvesper_crypto_sys.a`), which
/// a Vesper executable that verifies signatures links: the directory named by
/// `VESPER_CRYPTO_SYS_DIR`, else one beside this test's target directory, else
/// the Bazel runfiles.
fn crypto_link_dir() -> Option<PathBuf> {
    const LIBRARY: &str = "libvesper_crypto_sys.a";
    if let Some(dir) = std::env::var_os("VESPER_CRYPTO_SYS_DIR") {
        return Some(PathBuf::from(dir));
    }
    let exe = std::env::current_exe().ok()?;
    for dir in exe.ancestors().skip(1).take(3) {
        if dir.join(LIBRARY).is_file() {
            return Some(dir.to_path_buf());
        }
    }
    let runfiles = PathBuf::from(std::env::var_os("TEST_SRCDIR")?);
    let mut pending = vec![runfiles];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.file_name().is_some_and(|name| name == LIBRARY) {
                return Some(dir);
            }
        }
    }
    None
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vesper-tools-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// What a run left behind: its output and the bytes of each file in
/// `outputs` (`None` when missing).
#[derive(PartialEq)]
struct Outcome {
    status: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    outputs: Vec<Option<Vec<u8>>>,
}

/// The prefix of the staging names `vesper-cas` gives its temporary
/// directories: process, sequence and clock in hexadecimal after it.
const STAGING_PREFIX: &[u8] = b".vesper-staging-";
const STAGING_UNIQUE: &[u8] = b"<unique>";

/// `bytes` with what follows each [`STAGING_PREFIX`] (the name differs every
/// run) replaced by [`STAGING_UNIQUE`].
fn without_staging_names(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    let mut rest = bytes;
    while let Some(at) = rest
        .windows(STAGING_PREFIX.len())
        .position(|window| window == STAGING_PREFIX)
    {
        let end = at + STAGING_PREFIX.len();
        out.extend_from_slice(&rest[..end]);
        out.extend_from_slice(STAGING_UNIQUE);
        let unique = rest[end..]
            .iter()
            .take_while(|b| b.is_ascii_hexdigit() || **b == b'-')
            .count();
        rest = &rest[end + unique..];
    }
    out.extend_from_slice(rest);
    out
}

/// What `vesper-shot --json` prints for how long the render took, which
/// differs every run.
const RENDER_TIME_KEY: &[u8] = b"\"render_us\":";
const RENDER_TIME_ZERO: &[u8] = b"0";

/// `bytes` with the digits after each [`RENDER_TIME_KEY`] replaced by
/// [`RENDER_TIME_ZERO`].
fn without_render_time(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    let mut rest = bytes;
    while let Some(at) = rest
        .windows(RENDER_TIME_KEY.len())
        .position(|window| window == RENDER_TIME_KEY)
    {
        let end = at + RENDER_TIME_KEY.len();
        out.extend_from_slice(&rest[..end]);
        out.extend_from_slice(RENDER_TIME_ZERO);
        let digits = rest[end..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        rest = &rest[end + digits..];
    }
    out.extend_from_slice(rest);
    out
}

/// A card written as a PNG: the encoder decides the byte count, so the
/// tools are compared by what the image shows (its size and decoded pixels).
const PNG_SUFFIX: &str = ".png";
/// Where the byte count of a PNG card stands in what the tool prints.
const PNG_BYTES_KEYS: &[&[u8]] = &[b"\"bytes\":", b".png ("];

/// `bytes` with the digits after each of [`PNG_BYTES_KEYS`] replaced by 0.
fn without_png_size(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for key in PNG_BYTES_KEYS {
        let mut next = vec![];
        let mut rest = &out[..];
        while let Some(at) = rest.windows(key.len()).position(|window| window == *key) {
            let end = at + key.len();
            next.extend_from_slice(&rest[..end]);
            next.extend_from_slice(RENDER_TIME_ZERO);
            let digits = rest[end..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            rest = &rest[end + digits..];
        }
        next.extend_from_slice(rest);
        out = next;
    }
    out
}

/// The text standing for a PNG file: its size, sample layout and the digest
/// of the decoded pixels; the bytes themselves when they do not decode.
fn png_pixels(bytes: &[u8]) -> Vec<u8> {
    decoded_png(bytes).map_or_else(|| bytes.to_vec(), String::into_bytes)
}

fn decoded_png(bytes: &[u8]) -> Option<String> {
    let mut reader = png::Decoder::new(bytes).read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut pixels).ok()?;
    pixels.truncate(info.buffer_size());
    Some(format!(
        "png {}x{} {:?} {:?} pixels blake3:{}",
        info.width,
        info.height,
        info.color_type,
        info.bit_depth,
        blake3::hash(&pixels).to_hex()
    ))
}

/// What stands for the run directory in a message that names it (its name has
/// the process number in it).
const RUN_DIR: &[u8] = b"<run>";

/// `bytes` with the run directory `dir` replaced by [`RUN_DIR`].
fn without_run_dir(bytes: &[u8], dir: &Path) -> Vec<u8> {
    let name = dir.to_string_lossy();
    let name = name.as_bytes();
    let mut out = vec![];
    let mut rest = bytes;
    while let Some(at) = rest.windows(name.len()).position(|window| window == name) {
        out.extend_from_slice(&rest[..at]);
        out.extend_from_slice(RUN_DIR);
        rest = &rest[at + name.len()..];
    }
    out.extend_from_slice(rest);
    out
}

impl std::fmt::Debug for Outcome {
    /// The output as text, so a difference can be read.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "status {:?} stdout {:?} stderr {:?} outputs {:?}",
            self.status,
            String::from_utf8_lossy(&self.stdout),
            String::from_utf8_lossy(&self.stderr),
            self.outputs
        )
    }
}

/// Checked-in answers ("tool answers v1"): what the Rust tool printed and
/// wrote for each case, recorded once, so a tool whose Rust twin is deleted is
/// still compared with it (#6970).
///
/// One file per tool, `crates/vesper-tools/goldens/<tool>.answers`:
///
/// ```text
/// #vesper-tool-answers v1
/// #recorded-by rust <commit> <date>
/// <case>\t<arguments>\t<status>\t<stdout>\t<stderr>\t<output file>...
/// ```
///
/// `<case>` is the position of the case in its table (cases, then generated
/// cases), `<arguments>` the escaped arguments joined by a space (so a change
/// to a table cannot go unnoticed), and an output file is `-` when missing.
/// A stream is `=<escaped text>` when it is valid UTF-8 of at most
/// [`golden::INLINE_MAX`] bytes, else `blake3:<hex>:<length>`. The escapes are
/// `\\`, `\t`, `\n`, `\r` and `\xNN` for other control characters.
///
/// `VESPER_GOLDEN_BLESS=1` rewrites the files from the Vesper tools; the diff
/// of the change is the review.
mod golden {
    use super::*;
    use std::collections::BTreeMap;

    /// A stream up to this many bytes (valid UTF-8) is stored as text.
    pub const INLINE_MAX: usize = 1024;
    const FORMAT_LINE: &str = "#vesper-tool-answers v1";
    const PROVENANCE_PREFIX: &str = "#recorded-by ";
    const INLINE_PREFIX: char = '=';
    const MISSING_FILE: &str = "-";
    const NO_STATUS: &str = "signal";
    const BLESS_ENV: &str = "VESPER_GOLDEN_BLESS";
    /// The digits of a case number: tables stay sorted as text.
    const CASE_DIGITS: usize = 5;
    /// The provenance a blessed file gets.
    const BLESSED_BY: &str = "#recorded-by vesper (blessed from the Vesper tool)";

    pub fn escape(text: &str) -> String {
        let mut out = String::new();
        for c in text.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '\t' => out.push_str("\\t"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                c if c.is_control() => out.push_str(&format!("\\x{:02x}", c as u32)),
                c => out.push(c),
            }
        }
        out
    }

    fn stream(bytes: &[u8]) -> String {
        match std::str::from_utf8(bytes) {
            Ok(text) if bytes.len() <= INLINE_MAX => format!("{INLINE_PREFIX}{}", escape(text)),
            _ => format!("blake3:{}:{}", blake3::hash(bytes).to_hex(), bytes.len()),
        }
    }

    /// The row of `outcome` for the case at `index` run with `args`.
    pub fn row(index: usize, args: &[String], outcome: &Outcome) -> String {
        let mut fields = vec![
            format!("{index:0CASE_DIGITS$}"),
            escape(&args.join(" ")),
            outcome
                .status
                .map_or_else(|| NO_STATUS.to_string(), |code| code.to_string()),
            stream(&outcome.stdout),
            stream(&outcome.stderr),
        ];
        for file in &outcome.outputs {
            fields.push(match file {
                Some(bytes) => stream(bytes),
                None => MISSING_FILE.to_string(),
            });
        }
        fields.join("\t")
    }

    /// The tool whose JSON names the host it ran on (`vesper-simd`).
    const HOST_REPORTING_TOOL: &str = "simd";
    /// The architecture that tool's answers were recorded on.
    const RECORDED_ARCH: &str = "x86_64";
    /// The JSON keys whose values describe the host, each with the character
    /// that ends its value.
    const HOST_KEYS: [(&str, char); 2] =
        [("\"target\": \"", '"'), ("\"enabled_isa_flags\": [", ']')];
    const HOST_MASK: &str = "<host>";

    /// `row` with the host's target triple and ISA flags masked.
    fn host_neutral(row: &str) -> String {
        HOST_KEYS.iter().fold(row.to_string(), |text, &(key, end)| {
            masked_until(&text, key, end)
        })
    }

    /// `text` with what follows each `key` up to `end` replaced by
    /// [`HOST_MASK`].
    fn masked_until(text: &str, key: &str, end: char) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(key) {
            let start = at + key.len();
            out.push_str(&rest[..start]);
            out.push_str(HOST_MASK);
            rest = rest[start..].find(end).map_or("", |n| &rest[start + n..]);
        }
        out.push_str(rest);
        out
    }

    /// Whether `row` answers like `golden`. Off the architecture its answers
    /// were recorded on, the host-reporting tool names another host and its
    /// ISA flags; everything else must still match.
    fn same_answer(tool: &str, golden: &str, row: &str) -> bool {
        golden == row
            || (tool == HOST_REPORTING_TOOL
                && std::env::consts::ARCH != RECORDED_ARCH
                && host_neutral(golden) == host_neutral(row))
    }

    /// The goldens of one tool.
    pub struct Goldens {
        path: PathBuf,
        header: Vec<String>,
        rows: BTreeMap<String, String>,
        seen: Vec<String>,
        bless: bool,
        changed: usize,
    }

    fn directory() -> PathBuf {
        for base in [
            Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf(),
            PathBuf::from("crates/vesper-tools"),
        ] {
            let dir = base.join("goldens");
            if dir.is_dir() {
                return dir;
            }
        }
        panic!("no goldens directory beside the test")
    }

    impl Goldens {
        pub fn load(tool: &str) -> Goldens {
            let bless = std::env::var(BLESS_ENV).is_ok_and(|v| v != "0");
            let path = directory().join(format!("{tool}.answers"));
            let text = fs::read_to_string(&path).unwrap_or_default();
            let mut header = vec![];
            let mut rows = BTreeMap::new();
            for line in text.lines() {
                if line.starts_with('#') {
                    header.push(line.to_string());
                } else if let Some((case, _)) = line.split_once('\t') {
                    rows.insert(case.to_string(), line.to_string());
                }
            }
            assert!(
                bless || header.first().is_some_and(|line| line == FORMAT_LINE),
                "{}: not a tool answers file (run with {BLESS_ENV}=1 to write it)",
                path.display()
            );
            Goldens {
                path,
                header,
                rows,
                seen: vec![],
                bless,
                changed: 0,
            }
        }

        /// Compare `row` with the golden of its case; a difference is added to
        /// `differences` (or, when blessing, written).
        pub fn expect(&mut self, tool: &str, row: String, differences: &mut Vec<String>) {
            let case = row.split('\t').next().unwrap().to_string();
            self.seen.push(case.clone());
            match self.rows.get(&case) {
                Some(golden) if same_answer(tool, golden, &row) => {}
                _ if self.bless => {
                    self.rows.insert(case, row);
                    self.changed += 1;
                }
                Some(golden) => differences.push(format!(
                    "vesper-{tool} case {case}\n  golden: {golden}\n  vesper: {row}"
                )),
                None => differences.push(format!(
                    "vesper-{tool} case {case} has no golden row\n  vesper: {row}"
                )),
            }
        }

        /// A row for a case no table has any more is a difference too.
        pub fn finish(mut self, tool: &str, differences: &mut Vec<String>) {
            let stale: Vec<String> = self
                .rows
                .keys()
                .filter(|case| !self.seen.contains(case))
                .cloned()
                .collect();
            if self.bless {
                for case in &stale {
                    self.rows.remove(case);
                }
                let mut text = String::new();
                text.push_str(FORMAT_LINE);
                text.push('\n');
                let provenance = self
                    .header
                    .iter()
                    .find(|line| line.starts_with(PROVENANCE_PREFIX))
                    .map_or(BLESSED_BY, |line| line.as_str());
                text.push_str(provenance);
                text.push('\n');
                for row in self.rows.values() {
                    text.push_str(row);
                    text.push('\n');
                }
                fs::create_dir_all(self.path.parent().unwrap()).unwrap();
                fs::write(&self.path, text).unwrap();
                eprintln!(
                    "vesper-{tool}: {} rows written, {} changed, {} removed",
                    self.rows.len(),
                    self.changed,
                    stale.len()
                );
            } else {
                for case in stale {
                    differences.push(format!("vesper-{tool} golden case {case} has no case"));
                }
            }
        }
    }
}

/// The environment variable that limits a run to some tools (comma
/// separated names), for a quick loop on one tool or a host that cannot
/// build every fixture (Windows rejects `we:ird.ves`).
const ONLY_ENV: &str = "VESPER_TOOLS_ONLY";

fn selected(tool: &str) -> bool {
    match std::env::var(ONLY_ENV) {
        Ok(list) => list.split(',').any(|name| name == tool),
        Err(_) => true,
    }
}

/// Run `exe` on `case` inside the fresh directory `dir`.
fn run(exe: &Path, case: &Case, dir: &Path) -> Outcome {
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).unwrap();
    for (name, bytes) in case.files {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let mut setup_output = String::new();
    for setup in case.setup {
        let done = Command::new(exe)
            .args(*setup)
            .current_dir(dir)
            .output()
            .unwrap_or_else(|e| panic!("{}: {e}", exe.display()));
        setup_output = String::from_utf8_lossy(&done.stdout).trim().to_string();
    }
    let args: Vec<String> = case
        .args
        .iter()
        .map(|arg| arg.replace(SETUP_OUTPUT, &setup_output))
        .collect();
    let mut child = Command::new(exe)
        .args(&args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("{}: {e}", exe.display()));
    child.stdin.take().unwrap().write_all(case.stdin).unwrap();
    let output = child.wait_with_output().unwrap();
    let writes_png = case.outputs.iter().any(|name| name.ends_with(PNG_SUFFIX));
    let stdout = without_render_time(&without_run_dir(&output.stdout, dir));
    Outcome {
        status: output.status.code(),
        stdout: if writes_png {
            without_png_size(&stdout)
        } else {
            stdout
        },
        stderr: without_run_dir(&without_staging_names(&output.stderr), dir),
        outputs: case
            .outputs
            .iter()
            .map(|name| {
                let file = fs::read(dir.join(name)).ok();
                if name.ends_with(PNG_SUFFIX) {
                    file.map(|bytes| png_pixels(&bytes))
                } else {
                    file
                }
            })
            .collect(),
    }
}

#[test]
fn vesper_tools_match_their_answers() {
    let compiler = match vesper_tools::compiler::locate() {
        Ok(path) => path,
        Err(e) => {
            assert!(
                std::env::var_os("TEST_SRCDIR").is_none(),
                "no shipped compiler under Bazel: {e}"
            );
            eprintln!("skipped: no shipped compiler ({e})");
            return;
        }
    };
    let packages = packages();
    let dir = scratch("differential");
    let mut differences = vec![];
    for tool in TOOLS {
        if !selected(tool.name) {
            continue;
        }
        let exe = dir.join(format!(
            "vesper-{}{}",
            tool.name,
            std::env::consts::EXE_SUFFIX
        ));
        let mut build = Command::new(&compiler);
        build
            .arg("build")
            .arg(packages.join(tool.package))
            .arg("-o")
            .arg(&exe);
        if NEEDS_CRYPTO.contains(&tool.name) {
            let Some(search) = crypto_link_dir() else {
                assert!(
                    std::env::var_os("TEST_SRCDIR").is_none(),
                    "no libvesper_crypto_sys.a under Bazel for vesper-{}",
                    tool.name
                );
                eprintln!(
                    "skipped vesper-{}: no libvesper_crypto_sys.a (set VESPER_CRYPTO_SYS_DIR)",
                    tool.name
                );
                continue;
            };
            build.arg("--link-search").arg(search);
        }
        let built = build.output().unwrap();
        assert!(
            built.status.success(),
            "vesper build {}: {}",
            tool.package,
            String::from_utf8_lossy(&built.stderr)
        );
        let generated = (tool.generated)();
        let mut goldens = tool
            .rust
            .is_none()
            .then(|| golden::Goldens::load(tool.name));
        for (index, case) in tool.cases.iter().chain(&generated).enumerate() {
            // Both run in the same directory, one after the other: some
            // messages name it.
            let vesper = run(&exe, case, &dir.join("run"));
            let args: Vec<String> = case.args.iter().map(|arg| arg.to_string()).collect();
            let row = golden::row(index, &args, &vesper);
            if let Some(rust_exe) = tool.rust {
                let rust = run(Path::new(rust_exe), case, &dir.join("run"));
                if rust != vesper {
                    differences.push(format!(
                        "vesper-{} {:?}\n  rust:   {rust:?}\n  vesper: {vesper:?}",
                        tool.name, case.args,
                    ));
                }
            } else if let Some(goldens) = goldens.as_mut() {
                goldens.expect(tool.name, row, &mut differences);
            }
        }
        if let Some(goldens) = goldens {
            goldens.finish(tool.name, &mut differences);
        }
    }
    let _ = fs::remove_dir_all(&dir);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// The replay tool reads `.vchrono` bundles, which a table of constant bytes
/// cannot hold: this test makes them with `vesper_chrono`, then runs the Vesper
/// `replay` over the same files and arguments and compares it with the
/// goldens of the Rust tool.
mod replay {
    use super::*;
    use vesper_chrono::{
        Bundle, BundleKey, BundleLimits, FieldRule, FlightRecorder, HopKind, RecorderConfig,
        RedactionPolicy,
    };

    pub const KEY: [u8; 32] = [7; 32];
    const OTHER_KEY: [u8; 32] = [9; 32];
    pub const KEY_HEX: &str = "0707070707070707070707070707070707070707070707070707070707070707";
    pub const OTHER_KEY_HEX: &str =
        "0909090909090909090909090909090909090909090909090909090909090909";
    const PLACE: u64 = 0xab;
    const MAC_BYTES: usize = 32;
    const MAGIC_BYTES: usize = 8;
    const SECRET: &[u8] = b"hunter2-secret";
    /// How many of the cases succeed and fail, at least.
    const MIN_OK_CASES: usize = 40;
    const MIN_FAILED_CASES: usize = 60;
    /// Bytes of one wire header of a record.
    const HEADER_BYTES: usize = 32;
    /// Offsets in the body, after the magic: version, flags, metadata length.
    const VERSION_AT: usize = 8;
    const FLAGS_AT: usize = 12;
    const METADATA_LEN_AT: usize = 16;

    fn key() -> BundleKey {
        BundleKey::new(KEY)
    }

    pub fn recorder() -> FlightRecorder {
        FlightRecorder::new(RecorderConfig::small()).unwrap()
    }

    pub fn export(rec: &FlightRecorder, policy: &RedactionPolicy, metadata: &[u8]) -> Vec<u8> {
        Bundle::export(rec, policy, metadata, &key()).unwrap()
    }

    pub fn plain() -> Vec<u8> {
        let mut rec = recorder();
        rec.record_effect(0, 10, 1, 2, b"first").unwrap();
        rec.record_effect(1, 20, 3, 4, b"").unwrap();
        rec.record_effect(300, 20, 0x7fff, 0, b"third payload")
            .unwrap();
        export(&rec, &RedactionPolicy::new(), b"meta")
    }

    pub fn lineage(finish: Option<HopKind>) -> Vec<u8> {
        let mut rec = recorder();
        let txn = rec.mint_obligation(0, 1, 10, None).unwrap();
        rec.record_inout_write(0, 2, PLACE, 5).unwrap();
        rec.record_obligation_hop(0, 3, txn, HopKind::SinkMove, 11)
            .unwrap();
        let page = rec.mint_obligation(1, 4, 12, Some(txn)).unwrap();
        rec.record_inout_write(1, 5, PLACE, 6).unwrap();
        rec.record_inout_write(2, 6, 0x1_0000_0000, 7).unwrap();
        rec.record_obligation_hop(0, 7, txn, HopKind::Projection { place_hash: 77 }, 13)
            .unwrap();
        rec.record_obligation_hop(1, 8, page, HopKind::ChannelHandoff { to_fiber: 9 }, 14)
            .unwrap();
        rec.record_obligation_hop(0, 9, txn, HopKind::UnpackDischarge, 15)
            .unwrap();
        if let Some(kind) = finish {
            rec.record_obligation_hop(1, 10, page, kind, 16).unwrap();
        }
        export(&rec, &RedactionPolicy::new(), b"")
    }

    fn snapshots() -> Vec<u8> {
        let mut rec = recorder();
        rec.record_effect(0, 1, 1, 0, b"a").unwrap();
        rec.capture_snapshot(2, b"state after one").unwrap();
        rec.record_inout_write(0, 3, PLACE, 1).unwrap();
        rec.capture_snapshot(4, b"state after two").unwrap();
        rec.record_effect(0, 5, 1, 0, b"b").unwrap();
        export(&rec, &RedactionPolicy::new(), b"snap")
    }

    fn truncated() -> Vec<u8> {
        let mut rec = FlightRecorder::new(RecorderConfig {
            ring_bytes: 4096,
            max_records: 8,
            max_payload: 64,
            snapshot_slots: 0,
            snapshot_image_bytes: 0,
        })
        .unwrap();
        let old = rec.mint_obligation(0, 0, 1, None).unwrap();
        for t in 1..10 {
            rec.record_effect(0, t, 1, 0, b"filler").unwrap();
        }
        let child = rec.mint_obligation(1, 10, 2, Some(old)).unwrap();
        rec.record_obligation_hop(1, 11, old, HopKind::SinkMove, 3)
            .unwrap();
        rec.record_obligation_hop(1, 12, child, HopKind::UnpackDischarge, 4)
            .unwrap();
        rec.record_obligation_hop(1, 13, old, HopKind::UnpackDischarge, 5)
            .unwrap();
        export(&rec, &RedactionPolicy::new(), b"")
    }

    fn redacted() -> Vec<u8> {
        let mut rec = recorder();
        let mut payload = b"user=".to_vec();
        payload.extend_from_slice(SECRET);
        rec.record_effect(0, 1, 5, 6, &payload).unwrap();
        rec.record_effect(0, 2, 7, 8, b"0123456789").unwrap();
        rec.capture_snapshot(3, &payload).unwrap();
        let mut policy = RedactionPolicy::new();
        policy.secret_value(SECRET).unwrap();
        policy
            .pii_field(FieldRule {
                effect_id: 7,
                op_tag: 8,
                offset: 2,
                len: 3,
            })
            .unwrap();
        let mut metadata = b"token=".to_vec();
        metadata.extend_from_slice(SECRET);
        export(&rec, &policy, &metadata)
    }

    fn digest() -> Vec<u8> {
        let mut rec = recorder();
        rec.record_effect_digest(0, 1, 5, 6, b"outcome").unwrap();
        rec.record_effect(0, 2, 5, 7, b"kept").unwrap();
        export(&rec, &RedactionPolicy::new(), b"")
    }

    fn empty() -> Vec<u8> {
        export(&recorder(), &RedactionPolicy::new(), b"")
    }

    /// The parsed bundle, changed, sealed again under the same key.
    pub fn changed(bytes: &[u8], change: impl FnOnce(&mut Bundle)) -> Vec<u8> {
        let mut bundle = Bundle::open(bytes, &key(), &BundleLimits::default()).unwrap();
        change(&mut bundle);
        bundle.seal(&key()).unwrap()
    }

    /// The bytes with the body changed in place, the MAC recomputed.
    fn patched(bytes: &[u8], patch: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut body = bytes[..bytes.len() - MAC_BYTES].to_vec();
        patch(&mut body);
        let mac = blake3::keyed_hash(&KEY, &body);
        body.extend_from_slice(mac.as_bytes());
        body
    }

    fn put_u32(body: &mut [u8], at: usize, value: u32) {
        body[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Where the records start: after the metadata and 28 bytes of counts.
    fn records_at(body: &[u8]) -> usize {
        let metadata = u32::from_le_bytes(
            body[METADATA_LEN_AT..METADATA_LEN_AT + 4]
                .try_into()
                .unwrap(),
        );
        METADATA_LEN_AT + 4 + metadata as usize + 28
    }

    /// A name, the bundle it starts from and the change that breaks it.
    type Damage<'a> = (&'a str, &'a [u8], fn(&mut Bundle));

    pub fn files() -> Vec<(String, Vec<u8>)> {
        let lineage_open = lineage(Some(HopKind::SinkMove));
        let lineage_leak = lineage(Some(HopKind::Leak));
        let lineage_done = lineage(Some(HopKind::UnpackDischarge));
        let plain = plain();
        let mut files: Vec<(String, Vec<u8>)> = vec![
            ("plain.vchrono".into(), plain.clone()),
            ("empty.vchrono".into(), empty()),
            ("open.vchrono".into(), lineage_open),
            ("leak.vchrono".into(), lineage_leak),
            ("done.vchrono".into(), lineage_done.clone()),
            ("snapshots.vchrono".into(), snapshots()),
            ("truncated.vchrono".into(), truncated()),
            ("redacted.vchrono".into(), redacted()),
            ("digest.vchrono".into(), digest()),
            ("key.raw".into(), KEY.to_vec()),
            ("key.hex".into(), format!("  {KEY_HEX}\n").into_bytes()),
            ("key.upper".into(), KEY_HEX.to_uppercase().into_bytes()),
            ("key.short".into(), b"0707".to_vec()),
            (
                "key.nbsp".into(),
                format!("\u{a0}{KEY_HEX}\u{3000}").into_bytes(),
            ),
            ("key.latin1".into(), vec![0xff; 40]),
            ("other.raw".into(), OTHER_KEY.to_vec()),
        ];
        // Damage that the MAC catches.
        let mut flipped = plain.clone();
        let middle = flipped.len() / 2;
        flipped[middle] ^= 1;
        files.push(("flipped.vchrono".into(), flipped));
        let mut bad_mac = plain.clone();
        *bad_mac.last_mut().unwrap() ^= 1;
        files.push(("badmac.vchrono".into(), bad_mac));
        files.push((
            "short.vchrono".into(),
            plain[..MAGIC_BYTES + MAC_BYTES - 1].to_vec(),
        ));
        let mut bad_magic = plain.clone();
        bad_magic[0] = b'X';
        files.push(("magic.vchrono".into(), bad_magic));
        files.push(("garbage.vchrono".into(), vec![0u8; 100]));
        // Damage under a valid MAC.
        files.push((
            "version.vchrono".into(),
            patched(&plain, |b| put_u32(b, VERSION_AT, 2)),
        ));
        files.push((
            "flags.vchrono".into(),
            patched(&plain, |b| put_u32(b, FLAGS_AT, 1)),
        ));
        files.push((
            "metadata_limit.vchrono".into(),
            patched(&plain, |b| put_u32(b, METADATA_LEN_AT, 2 << 20)),
        ));
        files.push((
            "records_limit.vchrono".into(),
            patched(&plain, |b| {
                let at = records_at(b) - 4;
                put_u32(b, at, 5_000_000);
            }),
        ));
        files.push((
            "payload_limit.vchrono".into(),
            patched(&plain, |b| {
                let at = records_at(b) + HEADER_BYTES - 4;
                put_u32(b, at, 2 << 20);
            }),
        ));
        files.push((
            "truncated_body.vchrono".into(),
            patched(&plain, |b| b.truncate(b.len() - 6)),
        ));
        files.push((
            "trailing.vchrono".into(),
            patched(&plain, |b| b.extend_from_slice(b"xx")),
        ));
        files.push((
            "records_truncated.vchrono".into(),
            patched(&plain, |b| {
                let at = records_at(b);
                b.truncate(at + 4);
            }),
        ));
        // Validation failures of a well-formed encoding.
        let bundle_cases: &[Damage] = &[
            ("v_first_seq.vchrono", &plain, |b| b.evicted_records = 5),
            ("v_range.vchrono", &plain, |b| b.next_seq += 1),
            ("v_consecutive.vchrono", &plain, |b| {
                b.records[1].lamport_seq = 9;
            }),
            ("v_time.vchrono", &plain, |b| b.records[1].time_ns = 1),
            ("v_digest_size.vchrono", &plain, |b| {
                b.records[0].digest = true
            }),
            ("v_inout_size.vchrono", &lineage_done, |b| {
                let at = b
                    .records
                    .iter()
                    .position(|r| r.effect_id == 0xfff0)
                    .unwrap();
                b.records[at].payload.pop();
            }),
            ("v_obligation_size.vchrono", &lineage_done, |b| {
                let at = b
                    .records
                    .iter()
                    .position(|r| r.effect_id == 0xfff1)
                    .unwrap();
                b.records[at].payload.pop();
            }),
            ("v_hop_kind.vchrono", &lineage_done, |b| {
                let at = b
                    .records
                    .iter()
                    .position(|r| r.effect_id == 0xfff1)
                    .unwrap();
                b.records[at].payload[20] = 9;
            }),
            ("v_pad.vchrono", &lineage_done, |b| {
                let at = b
                    .records
                    .iter()
                    .position(|r| r.effect_id == 0xfff0)
                    .unwrap();
                b.records[at].payload[13] = 1;
            }),
            ("v_reserved.vchrono", &plain, |b| {
                b.records[0].effect_id = 0xfff9
            }),
            ("v_scheduler_digest.vchrono", &plain, |b| {
                b.records[0].effect_id = 0xfff3;
                b.records[0].digest = true;
                b.records[0].payload = vec![0; 32];
            }),
            ("v_snapshot_zero.vchrono", &snapshots(), |b| {
                b.snapshots[0].epoch_id = 0
            }),
            ("v_snapshot_after.vchrono", &snapshots(), |b| {
                b.snapshots[1].start_lamport_seq = 99;
            }),
            ("v_snapshot_order.vchrono", &snapshots(), |b| {
                b.snapshots.swap(0, 1)
            }),
            ("v_snapshot_marker.vchrono", &snapshots(), |b| {
                b.snapshots[0].epoch_id = 9
            }),
            ("v_redaction_record.vchrono", &redacted(), |b| {
                b.redactions[0].target = vesper_chrono::RedactionTarget::Record { lamport_seq: 99 };
            }),
            ("v_redaction_snapshot.vchrono", &redacted(), |b| {
                b.redactions[0].target = vesper_chrono::RedactionTarget::Snapshot { epoch_id: 77 };
            }),
            ("v_redaction_range.vchrono", &redacted(), |b| {
                b.redactions[0].len = 999
            }),
            // Replay-time lineage failures behind a valid bundle.
            ("l_double_mint.vchrono", &lineage_done, |b| {
                let at = b
                    .records
                    .iter()
                    .position(|r| r.effect_id == 0xfff1)
                    .unwrap();
                let copy = b.records[at].clone();
                let seq = b.records[at + 1].lamport_seq;
                let mut dup = copy;
                dup.lamport_seq = seq;
                b.records[at + 1] = dup;
            }),
        ];
        for (name, base, change) in bundle_cases {
            files.push(((*name).into(), changed(base, change)));
        }
        files
    }

    fn cases() -> Vec<Vec<String>> {
        let mut cases: Vec<Vec<String>> = Vec::new();
        let mut add = |args: &[&str]| cases.push(args.iter().map(|s| (*s).to_owned()).collect());
        for name in [
            "plain",
            "empty",
            "open",
            "leak",
            "done",
            "snapshots",
            "truncated",
            "redacted",
            "digest",
        ] {
            let file = format!("{name}.vchrono");
            add(&[&file, "--key", KEY_HEX]);
            add(&[&file, "--key", KEY_HEX, "--timeline"]);
            add(&["--timeline", "--key-file", "key.raw", &file]);
            add(&[&file, "--key-file", "key.hex", "--watch", "0xab"]);
            add(&[&file, "--key", KEY_HEX, "--watch", "171", "--before", "5"]);
            add(&[
                &file, "--key", KEY_HEX, "--watch", "0xAB", "--before", "0x2",
            ]);
            add(&[&file, "--key", KEY_HEX, "--watch", "4"]);
            add(&[&file, "--key", KEY_HEX, "--watch", "0xab", "--before", "0"]);
            add(&[&file, "--key", KEY_HEX, "--watch", "0xab", "--before", "99"]);
            add(&[&file, "--key", KEY_HEX, "--lineage", "1"]);
            add(&[&file, "--key", KEY_HEX, "--lineage", "2"]);
            add(&[&file, "--key", KEY_HEX, "--lineage", "3"]);
            add(&[&file, "--key", KEY_HEX, "--lineage", "0"]);
            add(&[
                &file,
                "--key",
                KEY_HEX,
                "--timeline",
                "--watch",
                "0x1",
                "--lineage",
                "2",
            ]);
        }
        for name in [
            "flipped",
            "badmac",
            "short",
            "magic",
            "garbage",
            "version",
            "flags",
            "metadata_limit",
            "records_limit",
            "payload_limit",
            "truncated_body",
            "trailing",
            "records_truncated",
            "v_first_seq",
            "v_range",
            "v_consecutive",
            "v_time",
            "v_digest_size",
            "v_inout_size",
            "v_obligation_size",
            "v_hop_kind",
            "v_pad",
            "v_reserved",
            "v_scheduler_digest",
            "v_snapshot_zero",
            "v_snapshot_after",
            "v_snapshot_order",
            "v_snapshot_marker",
            "v_redaction_record",
            "v_redaction_snapshot",
            "v_redaction_range",
            "l_double_mint",
        ] {
            let file = format!("{name}.vchrono");
            add(&[&file, "--key", KEY_HEX]);
        }
        // Keys.
        add(&["plain.vchrono", "--key", OTHER_KEY_HEX]);
        add(&["plain.vchrono", "--key-file", "other.raw"]);
        add(&["plain.vchrono", "--key-file", "key.upper"]);
        add(&["plain.vchrono", "--key-file", "key.nbsp"]);
        add(&["plain.vchrono", "--key-file", "key.short"]);
        add(&["plain.vchrono", "--key-file", "key.latin1"]);
        add(&["plain.vchrono", "--key-file", "missing.key"]);
        add(&["plain.vchrono", "--key", "0707"]);
        add(&["plain.vchrono", "--key", &format!(" {KEY_HEX} ")]);
        add(&["plain.vchrono", "--key", &KEY_HEX.replace("07", "0g")]);
        add(&["plain.vchrono", "--key", &format!("{KEY_HEX}00")]);
        add(&["plain.vchrono", "--key", ""]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--key", OTHER_KEY_HEX]);
        add(&["plain.vchrono", "--key", OTHER_KEY_HEX, "--key", KEY_HEX]);
        // Arguments.
        add(&[]);
        add(&["--help"]);
        add(&["-h"]);
        add(&["plain.vchrono", "--help", "--bogus"]);
        add(&["--bogus", "--help"]);
        add(&["plain.vchrono"]);
        add(&["--key", KEY_HEX]);
        add(&["--key"]);
        add(&["plain.vchrono", "--key"]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--watch"]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--watch", "x"]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--watch", "-1"]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--watch", "+5"]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--watch", "0x"]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--watch", "0x+1"]);
        add(&[
            "plain.vchrono",
            "--key",
            KEY_HEX,
            "--watch",
            "18446744073709551615",
        ]);
        add(&[
            "plain.vchrono",
            "--key",
            KEY_HEX,
            "--watch",
            "18446744073709551616",
        ]);
        add(&[
            "plain.vchrono",
            "--key",
            KEY_HEX,
            "--watch",
            "0xffffffffffffffff",
        ]);
        add(&[
            "plain.vchrono",
            "--key",
            KEY_HEX,
            "--watch",
            "0x10000000000000000",
        ]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--watch", "1_0"]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--before", "2"]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--before", "bad"]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--lineage", "-3"]);
        add(&["plain.vchrono", "--key", KEY_HEX, "--bogus"]);
        add(&["plain.vchrono", "--key", KEY_HEX, "-"]);
        add(&["plain.vchrono", "other.vchrono", "--key", KEY_HEX]);
        add(&["missing.vchrono", "--key", KEY_HEX]);
        add(&[".", "--key", KEY_HEX]);
        cases
    }

    pub fn run_owned(
        exe: &Path,
        args: &[String],
        files: &[(String, Vec<u8>)],
        dir: &Path,
    ) -> Outcome {
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir).unwrap();
        for (name, bytes) in files {
            fs::write(dir.join(name), bytes).unwrap();
        }
        let output = Command::new(exe)
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("{}: {e}", exe.display()));
        Outcome {
            status: output.status.code(),
            stdout: without_run_dir(&output.stdout, dir),
            stderr: without_run_dir(&output.stderr, dir),
            outputs: Vec::new(),
        }
    }

    #[test]
    fn vesper_replay_matches_its_answers() {
        let compiler = match vesper_tools::compiler::locate() {
            Ok(path) => path,
            Err(e) => {
                assert!(
                    std::env::var_os("TEST_SRCDIR").is_none(),
                    "no shipped compiler under Bazel: {e}"
                );
                eprintln!("skipped: no shipped compiler ({e})");
                return;
            }
        };
        let dir = scratch("replay");
        let exe = dir.join(format!("vesper-replay{}", std::env::consts::EXE_SUFFIX));
        let built = Command::new(&compiler)
            .arg("build")
            .arg(packages().join("vesper-tool-replay"))
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "vesper build vesper-tool-replay: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let files = files();
        let mut differences = vec![];
        let mut compared = 0;
        let mut succeeded = 0;
        let mut failed = 0;
        let mut goldens = golden::Goldens::load("replay");
        for (index, args) in cases().into_iter().enumerate() {
            let vesper = run_owned(&exe, &args, &files, &dir.join("vesper"));
            compared += 1;
            match vesper.status {
                Some(0) => succeeded += 1,
                _ => failed += 1,
            }
            goldens.expect(
                "replay",
                golden::row(index, &args, &vesper),
                &mut differences,
            );
        }
        goldens.finish("replay", &mut differences);
        let _ = fs::remove_dir_all(&dir);
        assert!(
            differences.is_empty(),
            "{} of {compared} differ:\n{}",
            differences.len(),
            differences.join("\n")
        );
        // The table must exercise both outcomes, or an empty comparison passes.
        assert!(
            succeeded >= MIN_OK_CASES && failed >= MIN_FAILED_CASES,
            "{succeeded} ok, {failed} failed"
        );
    }
}

/// `vesper-top`: reads traces, Chrono bundles and modules. The traces are
/// written here, the bundles come from `vesper_chrono` (those of the replay
/// tests, and scheduler recordings), the modules are small sources. A run of a
/// module measures its own time, so the digits of its output are masked.
mod top {
    use super::replay::{self, KEY_HEX};
    use super::*;
    use vesper_chrono::{
        Bundle, HopKind, RedactionPolicy,
        simpulse::{SimPulseTap, TraceEvent},
    };

    /// How many of the cases succeed and fail, at least.
    const MIN_OK_CASES: usize = 60;
    const MIN_FAILED_CASES: usize = 60;
    /// The reserved effect id of a scheduler record.
    const EFFECT_SCHEDULER: u16 = 0xFFF3;
    /// What stands for a run of digits in a masked output.
    const MASKED_DIGITS: u8 = b'#';

    fn fiber(
        id: u64,
        status: &str,
        (run, idle): (u64, u64),
        wake: &str,
        effects: &str,
        obligations: &str,
        wait: &str,
    ) -> String {
        format!(
            r#"{{"fiber_id":{id},"worker_core":{core},"status":"{status}","run_ns":{run},"idle_ns":{idle},"wake_to_poll_ns":[{wake}],"effect_stack":[{effects}],"obligations":[{obligations}]{wait}}}"#,
            core = id % 3
        )
    }

    fn snapshot(source: &str, extra: &str, fibers: &[String]) -> Vec<u8> {
        format!(
            r#"{{"schema_version":1,"source":"{source}"{extra},"fibers":[{}]}}"#,
            fibers.join(",")
        )
        .into_bytes()
    }

    fn traces() -> Vec<(String, Vec<u8>)> {
        let cyc = [
            fiber(
                1,
                "parked",
                (1000, 9000),
                "10,900,2000,50000,3000000",
                r#""Net","Fs""#,
                r#"{"obligation_id":7,"kind":"Socket","parked":true,"waiting_on_obligation":8}"#,
                "",
            ),
            fiber(
                2,
                "parked",
                (300, 100),
                "5",
                "",
                r#"{"obligation_id":8,"kind":"Lock","parked":true,"waiting_on_fiber":1},{"obligation_id":9,"kind":"File"}"#,
                r#","waiting_on_fiber":3"#,
            ),
            fiber(
                3,
                "running",
                (0, 0),
                "",
                r#""Clock""#,
                "",
                r#","waiting_on_fiber":2"#,
            ),
            fiber(
                4,
                "completed",
                (7, 0),
                "999,1000,9999,10000,99999,100000,999999,1000000",
                "",
                "",
                "",
            ),
        ];
        let quiet = [
            fiber(10, "runnable", (400, 600), "1,2,3", "", "", ""),
            fiber(2, "completed", (5, 5), "", r#""A","B","C""#, "", ""),
        ];
        let mut out: Vec<(String, Vec<u8>)> = vec![
            ("cycle.json".into(), snapshot("demo", "", &cyc)),
            ("quiet.json".into(), snapshot("demo", "", &quiet)),
            ("truncated.json".into(), snapshot("demo", r#","observer_truncated":true"#, &quiet)),
            ("nosource.json".into(), snapshot("", "", &quiet)),
            ("empty.json".into(), snapshot("none", "", &[])),
            (
                "unicode.json".into(),
                snapshot(
                    "caf\u{e9} \\\"q\\\" \\u0001",
                    "",
                    &[fiber(
                        1,
                        "parked",
                        (1, 1),
                        "",
                        r#""éffect","tab\there""#,
                        r#"{"obligation_id":1,"kind":"kéy\\n","parked":true}"#,
                        "",
                    )],
                ),
            ),
            (
                "selfwait.json".into(),
                snapshot(
                    "self",
                    "",
                    &[fiber(1, "parked", (1, 1), "", "", "", r#","waiting_on_fiber":1"#)],
                ),
            ),
            (
                "two_cycles.json".into(),
                snapshot(
                    "two",
                    "",
                    &[
                        fiber(1, "parked", (1, 1), "", "", "", r#","waiting_on_fiber":2"#),
                        fiber(2, "parked", (1, 1), "", "", "", r#","waiting_on_fiber":1"#),
                        fiber(3, "parked", (1, 1), "", "", "", r#","waiting_on_fiber":4"#),
                        fiber(4, "parked", (1, 1), "", "", "", r#","waiting_on_fiber":5"#),
                        fiber(5, "parked", (1, 1), "", "", "", r#","waiting_on_fiber":3"#),
                        fiber(6, "parked", (1, 1), "", "", "", r#","waiting_on_fiber":3"#),
                    ],
                ),
            ),
            (
                "dense.json".into(),
                snapshot(
                    "dense",
                    "",
                    &(1..=5)
                        .map(|id| {
                            let others: Vec<String> = (1..=5u64)
                                .filter(|o| *o != id)
                                .map(|o| {
                                    format!(
                                        r#"{{"obligation_id":{},"kind":"L","parked":true,"waiting_on_fiber":{o}}}"#,
                                        id * 10 + o
                                    )
                                })
                                .collect();
                            fiber(id, "parked", (10, 10), "", "", &others.join(","), "")
                        })
                        .collect::<Vec<_>>(),
                ),
            ),
            (
                "dup_ids.json".into(),
                snapshot(
                    "dup",
                    "",
                    &[
                        fiber(2, "parked", (1, 1), "", "", r#"{"obligation_id":5,"kind":"A"}"#, ""),
                        fiber(1, "parked", (2, 2), "", "", r#"{"obligation_id":5,"kind":"B","waiting_on_obligation":5}"#, ""),
                        fiber(2, "completed", (3, 3), "", "", "", ""),
                    ],
                ),
            ),
            (
                "maxnum.json".into(),
                snapshot(
                    "max",
                    "",
                    &[
                        fiber(u64::MAX, "running", (u64::MAX, u64::MAX), "18446744073709551615,0", "", "", ""),
                        fiber(1, "running", (u64::MAX, 1), "", "", "", ""),
                    ],
                ),
            ),
        ];
        let text = |name: &str, body: &str| (name.to_string(), body.as_bytes().to_vec());
        out.extend([
            text("bad_syntax.json", "{"),
            text("bad_empty.json", ""),
            text("bad_array.json", "[]"),
            text("bad_version.json", r#"{"schema_version":2,"fibers":[]}"#),
            text("bad_version0.json", r#"{"schema_version":0,"fibers":[]}"#),
            text("bad_version_big.json", r#"{"schema_version":4294967296,"fibers":[]}"#),
            text("bad_missing.json", r#"{"schema_version":1}"#),
            text("bad_missing_fiber.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1}]}"#),
            text("bad_unknown.json", r#"{"schema_version":1,"fibers":[],"extra":1}"#),
            text("bad_unknown_fiber.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1,"status":"parked","run_ns":1,"idle_ns":1,"zzz":0}]}"#),
            text("bad_status.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1,"status":"sleeping","run_ns":1,"idle_ns":1}]}"#),
            text("bad_status_type.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1,"status":3,"run_ns":1,"idle_ns":1}]}"#),
            text("bad_core.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1,"worker_core":65536,"status":"parked","run_ns":1,"idle_ns":1}]}"#),
            text("bad_negative.json", r#"{"schema_version":1,"fibers":[{"fiber_id":-1,"status":"parked","run_ns":1,"idle_ns":1}]}"#),
            text("bad_float.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1.5,"status":"parked","run_ns":1,"idle_ns":1}]}"#),
            text("bad_type.json", r#"{"schema_version":"1","fibers":[]}"#),
            text("bad_dup.json", r#"{"schema_version":1,"schema_version":1,"fibers":[]}"#),
            text("bad_trailing.json", r#"{"schema_version":1,"fibers":[]} x"#),
            text("bad_wake.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1,"status":"parked","run_ns":1,"idle_ns":1,"wake_to_poll_ns":[1,"a"]}]}"#),
            text("bad_effect.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1,"status":"parked","run_ns":1,"idle_ns":1,"effect_stack":[1]}]}"#),
            text("bad_ob.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1,"status":"parked","run_ns":1,"idle_ns":1,"obligations":[{"obligation_id":1}]}]}"#),
            text("bad_ob_unknown.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1,"status":"parked","run_ns":1,"idle_ns":1,"obligations":[{"obligation_id":1,"kind":"k","q":1}]}]}"#),
            text("bad_null.json", r#"{"schema_version":1,"fibers":null}"#),
            text("bad_option.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1,"status":"parked","run_ns":1,"idle_ns":1,"waiting_on_fiber":"x"}]}"#),
            text("null_option.json", r#"{"schema_version":1,"fibers":[{"fiber_id":1,"status":"parked","run_ns":1,"idle_ns":1,"waiting_on_fiber":null}]}"#),
            text("spaced.json", " \n{ \"schema_version\" : 1 , \"source\" : \"s\" , \"fibers\" : [ ] }\n"),
            ("bad_utf8.json".into(), b"{\"schema_version\":1,\"source\":\"\xff\",\"fibers\":[]}".to_vec()),
        ]);
        out
    }

    fn sources() -> Vec<(String, Vec<u8>)> {
        let text = |name: &str, body: &str| (name.to_string(), body.as_bytes().to_vec());
        vec![
            text("ok.ves", "fn main() -> u64 {\n    7\n}\n"),
            text(
                "other.ves",
                "fn go() -> u64 {\n    1\n}\nfn main() -> u64 {\n    2\n}\n",
            ),
            text("syntax.ves", "fn main( {\n"),
            text("semantic.ves", "fn main() -> u64 {\n    missing\n}\n"),
            text("args.ves", "fn main(x: u64) -> u64 {\n    x\n}\n"),
            text(
                "linear.ves",
                "linear struct Ticket {}\nfn main() -> Ticket {\n    Ticket {}\n}\n",
            ),
            ("bad_utf8.ves".into(), b"fn main() {\xff}\n".to_vec()),
            (
                "incomplete_utf8.ves".into(),
                b"fn main() { \xe2\x82".to_vec(),
            ),
        ]
    }

    fn event(json: &str) -> TraceEvent {
        serde_json::from_str(json).unwrap()
    }

    fn scheduler_bundle() -> Vec<u8> {
        let mut rec = replay::recorder();
        let steps: &[(u64, &str)] = &[
            (0, r#"{"Spawn":{"task":1,"at_ns":0}}"#),
            (0, r#"{"Spawn":{"task":2,"at_ns":0}}"#),
            (0, r#"{"Spawn":{"task":3,"at_ns":0}}"#),
            (5, r#"{"Dispatch":{"task":1,"at_ns":5,"round":1}}"#),
            (100, r#"{"Yield":{"task":1,"at_ns":100}}"#),
            (2000, r#"{"Dispatch":{"task":1,"at_ns":2000,"round":2}}"#),
            (
                2500,
                r#"{"Sleep":{"task":1,"completion":1,"deadline_ns":9000}}"#,
            ),
            (3000, r#"{"Dispatch":{"task":2,"at_ns":3000,"round":3}}"#),
            (
                3500,
                r#"{"SubmitIo":{"task":2,"completion":2,"scheduled":null}}"#,
            ),
            (9000, r#"{"ClockAdvance":{"from_ns":3500,"to_ns":9000}}"#),
            (
                9000,
                r#"{"TimerElapsed":{"task":1,"completion":1,"at_ns":9000}}"#,
            ),
            (
                9000,
                r#"{"IoCompleted":{"task":2,"completion":2,"at_ns":9000,"result":{"Success":{"bytes":3}}}}"#,
            ),
            (9100, r#"{"Dispatch":{"task":1,"at_ns":9100,"round":4}}"#),
            (9200, r#"{"CancelRequested":{"task":3,"at_ns":9200}}"#),
            (9300, r#"{"Dispatch":{"task":3,"at_ns":9300,"round":5}}"#),
            (20000, r#"{"Finish":{"task":3,"at_ns":20000}}"#),
            (
                50000,
                r#"{"Sleep":{"task":4,"completion":3,"deadline_ns":99}}"#,
            ),
            (50001, r#"{"ClockAdvance":{"from_ns":30000,"to_ns":40000}}"#),
            (50002, r#"{"Spawn":{"task":4,"at_ns":40000}}"#),
            (
                12_000_000,
                r#"{"Dispatch":{"task":4,"at_ns":12040000,"round":6}}"#,
            ),
            (
                12_100_000,
                r#"{"Dispatch":{"task":4,"at_ns":12100000,"round":7}}"#,
            ),
            (
                12_200_000,
                r#"{"SubmitIo":{"task":4,"completion":4,"scheduled":[5,{"Error":{"code":-3}}]}}"#,
            ),
            (
                12_300_000,
                r#"{"IoCompleted":{"task":4,"completion":4,"at_ns":12300000,"result":"Cancelled"}}"#,
            ),
            (12_400_000, r#"{"Finish":{"task":2,"at_ns":12400000}}"#),
        ];
        for (time_ns, json) in steps {
            SimPulseTap::record_event(&mut rec, *time_ns, &event(json)).unwrap();
        }
        rec.record_effect(7, 13_000_000, 0x1234, 1, b"io").unwrap();
        rec.record_effect(7, 13_000_001, 0x0001, 1, b"io").unwrap();
        rec.record_inout_write(8, 13_000_002, 0xab, 9).unwrap();
        let open = rec.mint_obligation(7, 13_000_003, 1, None).unwrap();
        rec.record_obligation_hop(
            7,
            13_000_004,
            open,
            HopKind::ChannelHandoff { to_fiber: 3 },
            2,
        )
        .unwrap();
        let moved = rec.mint_obligation(9, 13_000_005, 3, None).unwrap();
        rec.record_obligation_hop(9, 13_000_006, moved, HopKind::SinkMove, 4)
            .unwrap();
        let done = rec.mint_obligation(1, 13_000_007, 5, None).unwrap();
        rec.record_obligation_hop(1, 13_000_008, done, HopKind::UnpackDischarge, 6)
            .unwrap();
        replay::export(&rec, &RedactionPolicy::new(), b"sched")
    }

    /// `base` with the payload of its first scheduler record replaced.
    fn with_payload(base: &[u8], payload: &[u8]) -> Vec<u8> {
        replay::changed(base, |b: &mut Bundle| {
            let record = b
                .records
                .iter_mut()
                .find(|r| r.effect_id == EFFECT_SCHEDULER)
                .unwrap();
            record.payload = payload.to_vec();
        })
    }

    fn bundles() -> Vec<(String, Vec<u8>)> {
        let base = scheduler_bundle();
        let mut out: Vec<(String, Vec<u8>)> = vec![("sched.vchrono".into(), base.clone())];
        for (name, payload) in [
            ("garbage", &b"not json"[..]),
            ("missing", br#"{"Spawn":{"task":1}}"#),
            ("unknown", br#"{"Spawn":{"task":1,"at_ns":2,"x":3}}"#),
            ("duplicate", br#"{"Spawn":{"task":1,"task":2,"at_ns":2}}"#),
            ("seqform", br#"{"Spawn":[1,2]}"#),
            ("seqshort", br#"{"Spawn":[1]}"#),
            ("variant", br#"{"Wake":{"task":1,"at_ns":2}}"#),
            ("two_keys", br#"{"Spawn":{"task":1,"at_ns":2},"Yield":{"task":1,"at_ns":2}}"#),
            ("float", br#"{"Spawn":{"task":1,"at_ns":2.5}}"#),
            ("negative", br#"{"Spawn":{"task":-1,"at_ns":2}}"#),
            ("clock", br#"{"ClockAdvance":{"from_ns":1,"to_ns":2}}"#),
            ("scheduled_bad", br#"{"SubmitIo":{"task":1,"completion":1,"scheduled":[5]}}"#),
            ("result_bad", br#"{"IoCompleted":{"task":1,"completion":1,"at_ns":5,"result":{"Error":{"code":4294967296}}}}"#),
            ("result_unit", br#"{"IoCompleted":{"task":1,"completion":1,"at_ns":5,"result":{"Cancelled":null}}}"#),
            ("trailing", br#"{"Spawn":{"task":1,"at_ns":2}} x"#),
            ("empty", b""),
        ] {
            out.push((format!("sched_{name}.vchrono"), with_payload(&base, payload)));
        }
        out
    }

    fn files() -> Vec<(String, Vec<u8>)> {
        let mut files = replay::files();
        files.extend(traces());
        files.extend(sources());
        files.extend(bundles());
        files
    }

    fn cases() -> Vec<Vec<String>> {
        let mut cases: Vec<Vec<String>> = Vec::new();
        let mut add = |args: &[&str]| cases.push(args.iter().map(|s| (*s).to_owned()).collect());
        for (name, _) in traces() {
            add(&["--trace", &name]);
            add(&["--trace", &name, "--json"]);
            add(&["--no-banner", "--trace", &name]);
        }
        for name in [
            "cycle.json",
            "two_cycles.json",
            "dense.json",
            "selfwait.json",
            "quiet.json",
        ] {
            add(&["--trace", name, "--fail-on-cycle", "--no-banner"]);
            add(&["--json", "--fail-on-cycle", "--trace", name]);
        }
        for (name, _) in bundles() {
            add(&["--chrono", &name, "--key", KEY_HEX, "--no-banner"]);
            add(&["--chrono", &name, "--key", KEY_HEX, "--json"]);
        }
        for (name, _) in replay::files() {
            if name.ends_with(".vchrono") {
                add(&["--chrono", &name, "--key-file", "key.raw", "--no-banner"]);
            }
        }
        add(&["--chrono", "plain.vchrono", "--key", KEY_HEX, "--json"]);
        add(&[
            "--chrono",
            "open.vchrono",
            "--key-file",
            "key.hex",
            "--fail-on-cycle",
        ]);
        add(&["--chrono", "plain.vchrono", "--key-file", "key.upper"]);
        add(&["--chrono", "plain.vchrono", "--key-file", "key.short"]);
        add(&["--chrono", "plain.vchrono", "--key-file", "key.nbsp"]);
        add(&["--chrono", "plain.vchrono", "--key-file", "key.latin1"]);
        add(&["--chrono", "plain.vchrono", "--key-file", "other.raw"]);
        add(&["--chrono", "plain.vchrono", "--key-file", "missing.key"]);
        add(&["--chrono", "plain.vchrono"]);
        add(&["--chrono", "missing.vchrono", "--key", KEY_HEX]);
        add(&["--chrono", ".", "--key", KEY_HEX]);
        add(&["--chrono", "plain.vchrono", "--key", "zz"]);
        add(&[
            "--chrono",
            "plain.vchrono",
            "--key",
            &replay::OTHER_KEY_HEX.to_uppercase(),
        ]);
        add(&[
            "--chrono",
            "plain.vchrono",
            "--key",
            &format!(" {KEY_HEX}\t"),
        ]);
        add(&["--chrono", "plain.vchrono", "--key", replay::OTHER_KEY_HEX]);
        add(&["--chrono", "plain.vchrono", "--key"]);
        add(&["--chrono"]);
        add(&["--chrono", "a", "--chrono", "b"]);
        add(&["--trace", "a", "--trace", "b"]);
        add(&["--trace"]);
        add(&["--key-file"]);
        add(&["--write-trace"]);
        add(&["--entry"]);
        add(&["--fuel"]);
        add(&["--fuel", "x"]);
        add(&["--fuel", "-1"]);
        add(&["--fuel", "+5", "ok.ves"]);
        add(&["--fuel", "18446744073709551616", "ok.ves"]);
        add(&["--help"]);
        add(&["-h", "--bogus"]);
        add(&["--bogus", "--help"]);
        add(&["--bogus"]);
        add(&["-x"]);
        add(&["-"]);
        add(&[]);
        add(&["a.ves", "b.ves"]);
        add(&["--trace", "quiet.json", "ok.ves"]);
        add(&[
            "--trace",
            "quiet.json",
            "--chrono",
            "plain.vchrono",
            "--key",
            KEY_HEX,
        ]);
        add(&["--trace", "missing.json"]);
        add(&["--trace", "."]);
        add(&["--trace", "quiet.json", "--write-trace", "copy.json"]);
        add(&[
            "--trace",
            "cycle.json",
            "--write-trace",
            "copy.json",
            "--json",
        ]);
        add(&["--trace", "nosource.json", "--write-trace", "copy.json"]);
        add(&["--trace", "truncated.json", "--write-trace", "copy.json"]);
        add(&["--trace", "unicode.json", "--write-trace", "copy.json"]);
        add(&["--trace", "maxnum.json", "--write-trace", "copy.json"]);
        add(&["--trace", "null_option.json", "--write-trace", "copy.json"]);
        add(&[
            "--chrono",
            "sched.vchrono",
            "--key",
            KEY_HEX,
            "--write-trace",
            "copy.json",
        ]);
        add(&[
            "--trace",
            "quiet.json",
            "--write-trace",
            "no_such_dir/copy.json",
        ]);
        for source in [
            "ok.ves",
            "other.ves",
            "syntax.ves",
            "semantic.ves",
            "args.ves",
            "linear.ves",
            "bad_utf8.ves",
            "incomplete_utf8.ves",
            "missing.ves",
            ".",
        ] {
            add(&[source, "--no-banner"]);
            add(&[source, "--json"]);
            add(&[source, "--entry", "go", "--json"]);
            add(&[source, "--entry", "nope"]);
            add(&[
                source,
                "--fuel",
                "3",
                "--json",
                "--write-trace",
                "copy.json",
            ]);
        }
        cases
    }

    /// The digits of `bytes` masked, for output that carries a measured time.
    fn masked(bytes: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        for &b in bytes {
            if b.is_ascii_digit() {
                if out.last() != Some(&MASKED_DIGITS) {
                    out.push(MASKED_DIGITS);
                }
            } else {
                out.push(b);
            }
        }
        out
    }

    fn outcome(exe: &Path, args: &[String], files: &[(String, Vec<u8>)], dir: &Path) -> Outcome {
        let mut run = replay::run_owned(exe, args, files, dir);
        let module = args.iter().any(|a| a.ends_with(".ves"));
        // The banner names the host the tool runs on.
        let host = format!(
            "target: {}-{} (",
            std::env::consts::ARCH,
            std::env::consts::OS
        );
        run.stdout = String::from_utf8_lossy(&run.stdout)
            .replace(&host, "target: <host> (")
            .into_bytes();
        // A failed write names its staging file, which carries the process id.
        if args.iter().any(|a| a == "no_such_dir/copy.json") {
            run.stderr = masked(&run.stderr);
        }
        if module {
            run.stdout = masked(&run.stdout);
            run.stderr = masked(&run.stderr);
        }
        // The files a case writes are part of its answer.
        run.outputs = vec![
            fs::read(dir.join("copy.json"))
                .ok()
                .map(|b| if module { masked(&b) } else { b }),
        ];
        run
    }

    #[test]
    fn vesper_top_matches_its_answers() {
        let compiler = match vesper_tools::compiler::locate() {
            Ok(path) => path,
            Err(e) => {
                assert!(
                    std::env::var_os("TEST_SRCDIR").is_none(),
                    "no shipped compiler under Bazel: {e}"
                );
                eprintln!("skipped: no shipped compiler ({e})");
                return;
            }
        };
        let dir = scratch("top");
        let exe = dir.join(format!("vesper-top{}", std::env::consts::EXE_SUFFIX));
        let built = Command::new(&compiler)
            .arg("build")
            .arg(packages().join("vesper-tool-top"))
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "vesper build vesper-tool-top: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let files = files();
        let mut differences = vec![];
        let mut compared = 0;
        let mut succeeded = 0;
        let mut failed = 0;
        let mut goldens = golden::Goldens::load("top");
        for (index, args) in cases().into_iter().enumerate() {
            let vesper = outcome(&exe, &args, &files, &dir.join("vesper"));
            compared += 1;
            match vesper.status {
                Some(0) => succeeded += 1,
                _ => failed += 1,
            }
            goldens.expect("top", golden::row(index, &args, &vesper), &mut differences);
        }
        goldens.finish("top", &mut differences);
        let _ = fs::remove_dir_all(&dir);
        assert!(
            differences.is_empty(),
            "{} of {compared} differ:\n{}",
            differences.len(),
            differences.join("\n")
        );
        // The table must exercise both outcomes, or an empty comparison passes.
        assert!(
            succeeded >= MIN_OK_CASES && failed >= MIN_FAILED_CASES,
            "{succeeded} ok, {failed} failed"
        );
    }
}
