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

/// One way of running a tool: in a fresh directory holding `files`, with
/// these arguments and standard input. The bytes of every file in `outputs`
/// afterwards (or that it is missing) are compared too.
struct Case {
    args: &'static [&'static str],
    stdin: &'static [u8],
    files: &'static [(&'static str, &'static [u8])],
    outputs: &'static [&'static str],
}

const fn args(args: &'static [&'static str]) -> Case {
    Case {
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

/// Run `exe` on `case` inside the fresh directory `dir`.
fn run(exe: &Path, case: &Case, dir: &Path) -> Outcome {
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).unwrap();
    for (name, bytes) in case.files {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let mut child = Command::new(exe)
        .args(case.args)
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
        stderr: output.stderr,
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
            let rust = run(Path::new(tool.rust), case, &dir.join("rust"));
            let vesper = run(&exe, case, &dir.join("vesper"));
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
