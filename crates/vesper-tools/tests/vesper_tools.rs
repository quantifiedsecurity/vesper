//! The Vesper `vesper-<tool>` executables against their Rust twins (#6647).
//!
//! Each tool in [`TOOLS`] has a Vesper package under `packages/`. The test
//! builds it with the shipped compiler into `vesper-<tool>` and runs it and the
//! Rust binary of this crate on the same arguments and standard input. The
//! standard output, standard error and exit status must be equal, byte for
//! byte. A tool leaves the Rust table when its row has no difference.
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

/// A tool with a Vesper package: its name, the Rust binary, the package
/// directory under `packages/` and the cases.
struct Tool {
    name: &'static str,
    rust: &'static str,
    package: &'static str,
    cases: &'static [Case],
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

const TOOLS: &[Tool] = &[
    Tool {
        name: "traceparent",
        rust: env!("CARGO_BIN_EXE_vesper-traceparent"),
        package: "vesper-tool-traceparent",
        cases: TRACEPARENT_CASES,
    },
    Tool {
        name: "tee",
        rust: env!("CARGO_BIN_EXE_vesper-tee"),
        package: "vesper-tool-tee",
        cases: TEE_CASES,
    },
    Tool {
        name: "json",
        rust: env!("CARGO_BIN_EXE_vesper-json"),
        package: "vesper-tool-json",
        cases: JSON_CASES,
    },
    Tool {
        name: "semver",
        rust: env!("CARGO_BIN_EXE_vesper-semver"),
        package: "vesper-tool-semver",
        cases: SEMVER_CASES,
    },
    Tool {
        name: "sbom",
        rust: env!("CARGO_BIN_EXE_vesper-sbom"),
        package: "vesper-tool-sbom",
        cases: SBOM_CASES,
    },
    Tool {
        name: "cas",
        rust: env!("CARGO_BIN_EXE_vesper-cas"),
        package: "vesper-tool-cas",
        cases: CAS_CASES,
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
            return fs::canonicalize(dir).unwrap();
        }
    }
    panic!("no packages directory beside the test")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vesper-tools-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// What a run left behind: its output and the bytes of each file in
/// `outputs` (`None` when missing).
#[derive(PartialEq, Debug)]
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
    Outcome {
        status: output.status.code(),
        stdout: output.stdout,
        stderr: without_staging_names(&output.stderr),
        outputs: case
            .outputs
            .iter()
            .map(|name| fs::read(dir.join(name)).ok())
            .collect(),
    }
}

#[test]
fn vesper_tools_match_their_rust_twins() {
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
        let exe = dir.join(format!(
            "vesper-{}{}",
            tool.name,
            std::env::consts::EXE_SUFFIX
        ));
        let built = Command::new(&compiler)
            .arg("build")
            .arg(packages.join(tool.package))
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "vesper build {}: {}",
            tool.package,
            String::from_utf8_lossy(&built.stderr)
        );
        for case in tool.cases {
            // Both run in the same directory, one after the other: some
            // messages name it.
            let rust = run(Path::new(tool.rust), case, &dir.join("run"));
            let vesper = run(&exe, case, &dir.join("run"));
            if rust != vesper {
                differences.push(format!(
                    "vesper-{} {:?}\n  rust:   {rust:?}\n  vesper: {vesper:?}",
                    tool.name, case.args,
                ));
            }
        }
    }
    let _ = fs::remove_dir_all(&dir);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// The replay tool reads `.vchrono` bundles, which a table of constant bytes
/// cannot hold: this test makes them with `vesper_chrono`, then runs the Rust
/// and the Vesper `replay` over the same files and arguments.
mod replay {
    use super::*;
    use vesper_chrono::{
        Bundle, BundleKey, BundleLimits, FieldRule, FlightRecorder, HopKind, RecorderConfig,
        RedactionPolicy,
    };

    const KEY: [u8; 32] = [7; 32];
    const OTHER_KEY: [u8; 32] = [9; 32];
    const KEY_HEX: &str = "0707070707070707070707070707070707070707070707070707070707070707";
    const OTHER_KEY_HEX: &str = "0909090909090909090909090909090909090909090909090909090909090909";
    const PLACE: u64 = 0xab;
    const MAC_BYTES: usize = 32;
    const MAGIC_BYTES: usize = 8;
    const SECRET: &[u8] = b"hunter2-secret";
    /// How many of the cases succeed and fail in the Rust tool, at least.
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

    fn recorder() -> FlightRecorder {
        FlightRecorder::new(RecorderConfig::small()).unwrap()
    }

    fn export(rec: &FlightRecorder, policy: &RedactionPolicy, metadata: &[u8]) -> Vec<u8> {
        Bundle::export(rec, policy, metadata, &key()).unwrap()
    }

    fn plain() -> Vec<u8> {
        let mut rec = recorder();
        rec.record_effect(0, 10, 1, 2, b"first").unwrap();
        rec.record_effect(1, 20, 3, 4, b"").unwrap();
        rec.record_effect(300, 20, 0x7fff, 0, b"third payload")
            .unwrap();
        export(&rec, &RedactionPolicy::new(), b"meta")
    }

    fn lineage(finish: Option<HopKind>) -> Vec<u8> {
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
    fn changed(bytes: &[u8], change: impl FnOnce(&mut Bundle)) -> Vec<u8> {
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

    fn files() -> Vec<(String, Vec<u8>)> {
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

    fn run_owned(exe: &Path, args: &[String], files: &[(String, Vec<u8>)], dir: &Path) -> Outcome {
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
            stdout: output.stdout,
            stderr: output.stderr,
            outputs: Vec::new(),
        }
    }

    #[test]
    fn vesper_replay_matches_its_rust_twin() {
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
        for args in cases() {
            let rust = run_owned(
                Path::new(env!("CARGO_BIN_EXE_vesper-replay")),
                &args,
                &files,
                &dir.join("rust"),
            );
            let vesper = run_owned(&exe, &args, &files, &dir.join("vesper"));
            compared += 1;
            match rust.status {
                Some(0) => succeeded += 1,
                _ => failed += 1,
            }
            if rust != vesper {
                differences.push(format!(
                    "vesper-replay {args:?}\n  rust:   {rust:?}\n  vesper: {vesper:?}"
                ));
            }
        }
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
