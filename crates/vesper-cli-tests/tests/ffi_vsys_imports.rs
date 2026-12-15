//! `.vsys` types imported through packages (self-hosting SH5 lane 3,
//! #1326), moved off the Rust `vsys_package_imports` test (#6851, part of
//! #6801). The twin `vsys_package_imports.rs` covers the plain import, its
//! executable and its library build; this file has the rest.
//!
//! A package that names a `.vsys` library in its manifest carries it to every
//! package that depends on it, and its types (extern types, enums) keep their
//! global names, so a `use` of the carrying package's root may name them. A
//! package that does not carry the library exports no such types; a name the
//! library does not declare is unknown; the types live at the root, not in
//! modules; an alias, a qualified path and a re-export through a middle
//! package name the one nominal type; and an importer may not declare the
//! name it imports. The real `@vesper/cranelift` handles import this way.
//!
//! Not moved: that a root `pub use` of a library type is not one of the
//! package's exported items (`Package::module.public_items` is a Rust API),
//! and the JIT runs with Rust stand-in symbols (the executable run of the
//! plain import is in the twin; the shared-type graph runs here over a C
//! library).
#[path = "support/ffi.rs"]
mod ffi;
mod support;

use ffi::Temp;
use std::path::PathBuf;

/// The library name in the graph's `.vsys` (`link = "static"`).
const LIBRARY: &str = "probe";

/// What `main` returns in the shared-type graph: 5 opened, 10 bumped.
const SHARED_TYPE_RESULT: i32 = 15;

const PROBE_VSYS: &str = "sys library Probe (target = \"@TARGET@\", abi = \"@ABI@\", link = \"static\", name = \"probe\", \
     artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {
    linear extern type Counter;
    enum Step: u32 { One = 1, Ten = 10 }
    fn probe_open(start: u64) -> ForeignVal[Option[Counter]];
    fn probe_bump(inout c: Counter, step: Step) -> ForeignVal[u64];
    fn probe_close(sink c: Counter) -> ForeignVal[u64];
}
";

/// A heap counter behind the `Counter` handle word.
const PROBE_C: &str = "#include <stdint.h>\n#include <stdlib.h>\n\
     uint64_t *probe_open(uint64_t s) { uint64_t *c = malloc(8); *c = s; return c; }\n\
     uint64_t probe_bump(uint64_t *c, uint32_t step) { *c += step; return *c; }\n\
     uint64_t probe_close(uint64_t *c) { uint64_t v = *c; free(c); return v; }\n";

fn manifest(name: &str, deps: &[(&str, &str)], vsys: bool) -> String {
    let mut out = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2026\"\ncapability_ceiling = [\"Ffi[Probe]\"]\n"
    );
    if vsys {
        out.push_str("vsys = [\"sys/probe.vsys\"]\n");
    }
    if !deps.is_empty() {
        out.push_str("\n[dependencies]\n");
        for (dep, path) in deps {
            out.push_str(&format!(
                "\"{dep}\" = {{ version = \"^0.1\", path = \"{path}\" }}\n"
            ));
        }
    }
    out
}

/// `@t/counter` carries `Probe`; its functions take and give `Counter`
/// handles without naming the library in a `use` (the type is global).
const COUNTER_LIB: &str = "\
pub fn open(start: u64) -> Option[Counter] eff [Ffi[Probe]] {
    Probe::probe_open(start)
}

pub fn bump(inout c: Counter, step: Step) -> u64 eff [Ffi[Probe]] {
    Probe::probe_bump(inout c, step)
}

pub fn close(sink c: Counter) -> u64 eff [Ffi[Probe]] {
    Probe::probe_close(sink c)
}
";

/// `@t/app` imports `Counter` and `Step` from `@t/counter`.
const APP_MAIN: &str = "\
use @t/counter::{Counter, Step, open, bump, close};

fn twice(inout c: Counter) -> u64 eff [Ffi[Probe]] {
    bump(inout c, Step::One);
    bump(inout c, Step::Ten)
}

pub fn main() -> u64 eff [Ffi[Probe]] {
    match open(30) {
        Option::Some(c) => {
            let mut c = c;
            twice(inout c);
            close(sink c)
        },
        Option::None => 0,
    }
}
";

/// The graph `@t/app` -> `@t/counter`; `vsys` says whether `@t/counter`'s
/// manifest names its library.
fn graph(t: &Temp, vsys: bool, main: &str) -> PathBuf {
    t.write("counter/Loom.toml", &manifest("@t/counter", &[], vsys));
    t.write("counter/sys/probe.vsys", PROBE_VSYS);
    t.write("counter/src/lib.ves", COUNTER_LIB);
    t.write(
        "app/Loom.toml",
        &manifest("@t/app", &[("@t/counter", "../counter")], false),
    );
    t.write("app/src/main.ves", main);
    t.0.join("app")
}

/// Whether some diagnostic of `dir`'s check is exactly `want`.
fn reports(dir: &std::path::Path, want: &str) -> bool {
    let outcome = ffi::check_dir(dir);
    assert!(!outcome.ok, "accepted");
    outcome.messages.iter().any(|m| m == want)
}

#[test]
fn a_dependency_s_extern_type_is_importable() {
    let t = Temp::new("use");
    let app = graph(&t, true, APP_MAIN);
    let outcome = ffi::check_dir(&app);
    assert!(outcome.ok, "{}", outcome.text);
}

/// Without the manifest field `@t/counter` carries no library, and the
/// import is the old E0111 (with the hint about libraries).
#[test]
fn only_a_package_that_carries_the_library_exports_its_types() {
    let t = Temp::new("nocarry");
    let app = graph(&t, false, APP_MAIN);
    assert!(reports(
        &app,
        "E0111 module @t/counter has no item 'Counter'"
    ));
    // A name the library does not declare is still unknown.
    let t = Temp::new("unknown");
    let app = graph(
        &t,
        true,
        "use @t/counter::{Countr};\n\npub fn main() -> u64 {\n    0\n}\n",
    );
    assert!(reports(
        &app,
        "E0111 module @t/counter has no item 'Countr'"
    ));
    // The library's types live at the package root, not in its modules.
    let t = Temp::new("submodule");
    let app = graph(
        &t,
        true,
        "use @t/counter::util::{Counter};\n\npub fn main() -> u64 {\n    0\n}\n",
    );
    t.write("counter/src/util.ves", "pub fn one() -> u64 {\n    1\n}\n");
    assert!(reports(
        &app,
        "E0111 module @t/counter::util has no item 'Counter'"
    ));
}

/// An alias, a qualified path and a re-export through a middle package all
/// name the one nominal type: a handle `@t/mid` opens is bumped by `@t/app`
/// and closed by `@t/counter`.
#[test]
fn every_importer_names_the_same_type() {
    let t = Temp::new("same");
    let app = graph(&t, true, "");
    t.write(
        "mid/Loom.toml",
        &manifest("@t/mid", &[("@t/counter", "../counter")], false),
    );
    t.write(
        "mid/src/lib.ves",
        "pub use @t/counter::{Counter};\nuse @t/counter::{Counter as Handle, open};\n\n\
         pub fn start() -> Option[Handle] eff [Ffi[Probe]] {\n    open(5)\n}\n",
    );
    t.write(
        "app/Loom.toml",
        &manifest(
            "@t/app",
            &[("@t/counter", "../counter"), ("@t/mid", "../mid")],
            false,
        ),
    );
    t.write(
        "app/src/main.ves",
        "use @t/mid::{Counter, start};\nuse @t/counter::{bump, close};\n\n\
         fn ten(inout c: @t/counter::Counter) -> u64 eff [Ffi[Probe]] {\n    \
         bump(inout c, @t/counter::Step::Ten)\n}\n\n\
         fn both(inout c: Counter) -> u64 eff [Ffi[Probe]] {\n    ten(inout c)\n}\n\n\
         pub fn main() -> u64 eff [Ffi[Probe]] {\n    \
         match start() {\n        Option::Some(c) => {\n            let mut c = c;\n            \
         both(inout c);\n            close(sink c)\n        },\n        Option::None => 0,\n    }\n}\n",
    );
    let outcome = ffi::check_dir(&app);
    assert!(outcome.ok, "{}", outcome.text);
    #[cfg(target_os = "linux")]
    if ffi::have_c_tools() {
        t.write("c/probe.c", PROBE_C);
        ffi::static_archive(&t.0.join("c"), &[&t.0.join("c/probe.c")], LIBRARY);
        let status = ffi::build_and_run(&app, &t.0.join("app.bin"), &t.0.join("c"));
        assert_eq!(status, Some(SHARED_TYPE_RESULT));
    }
}

/// The importer may not declare the name it imports, as for any item.
#[test]
fn an_imported_type_collides_with_a_declared_one() {
    let t = Temp::new("clash");
    let app = graph(
        &t,
        true,
        "use @t/counter::{Counter};\n\nstruct Counter {\n    n: u64,\n}\n\npub fn main() -> u64 {\n    0\n}\n",
    );
    let outcome = ffi::check_dir(&app);
    assert!(!outcome.ok, "accepted");
    assert!(
        outcome
            .messages
            .iter()
            .any(|m| m.contains("'Counter' is both declared in this module and imported")),
        "{:?}",
        outcome.messages
    );
}

/// The wrappers of an imported library's handle drop it on every path the
/// checker accepts: an importer's function may take a `sink` handle and
/// finalize it through the dependency (SH4 lane 1, gap 1).
#[test]
fn a_package_drops_an_imported_handle() {
    let t = Temp::new("drop");
    let app = graph(
        &t,
        true,
        "use @t/counter::{Counter, open, close};\n\n\
         pub fn drop_counter(sink c: Counter) -> u64 eff [Ffi[Probe]] {\n    close(sink c)\n}\n\n\
         pub fn open_and_drop(start: u64) -> u64 eff [Ffi[Probe]] {\n    \
         match open(start) {\n        Option::Some(c) => drop_counter(sink c),\n        Option::None => 0,\n    }\n}\n\n\
         pub fn main() -> u64 eff [Ffi[Probe]] {\n    open_and_drop(3)\n}\n",
    );
    let outcome = ffi::check_dir(&app);
    assert!(outcome.ok, "{}", outcome.text);
}

/// Programs over the imported linear `Counter` handle, each the body of
/// `main` in `@t/app`, and the code the checker refuses it with, or `None`
/// when it checks (#2701: the linear rules the `@vesper/cranelift` handles
/// used to be tested with).
const LINEAR_HANDLE_CASES: &[(&str, &str, Option<&str>)] = &[
    (
        "leaked handle",
        "match open(1) {
        Option::Some(c) => 0,
        Option::None => 1,
    }",
        Some("E0302"),
    ),
    (
        "handle closed twice",
        "match open(1) {
        Option::Some(c) => {
            close(sink c);
            close(sink c)
        },
        Option::None => 1,
    }",
        Some("E0303"),
    ),
    (
        "handle closed on one branch",
        "match open(1) {
        Option::Some(c) => {
            let mut c = c;
            if bump(inout c, Step::One) == 7 {
                close(sink c);
            }
            0
        },
        Option::None => 1,
    }",
        Some("E0309"),
    ),
    (
        "handle closed in a loop",
        "match open(1) {
        Option::Some(c) => {
            for i in 0..3 {
                close(sink c);
            }
            0
        },
        Option::None => 1,
    }",
        Some("E0303"),
    ),
    (
        "handle closed once",
        "match open(1) {
        Option::Some(c) => close(sink c),
        Option::None => 1,
    }",
        None,
    ),
    (
        "handle consumed on every path",
        "match open(1) {
        Option::Some(c) => {
            let mut c = c;
            if bump(inout c, Step::One) == 7 {
                close(sink c);
                return 3;
            }
            close(sink c)
        },
        Option::None => 1,
    }",
        None,
    ),
];

#[test]
fn linear_rules_hold_for_an_imported_handle() {
    for (label, body, code) in LINEAR_HANDLE_CASES {
        let t = Temp::new("linear");
        let main = format!(
            "use @t/counter::{{Counter, Step, open, bump, close}};\n\n\
             pub fn main() -> u64 eff [Ffi[Probe]] {{\n    {body}\n}}\n"
        );
        let app = graph(&t, true, &main);
        let outcome = ffi::check_dir(&app);
        match code {
            None => assert!(outcome.ok, "{label}: {}", outcome.text),
            Some(code) => {
                assert!(!outcome.ok, "{label}: accepted");
                assert!(
                    outcome.codes.iter().any(|c| c == code),
                    "{label}: want {code}, got {:?}",
                    outcome.codes
                );
            }
        }
    }
}

/// An SH4 package over the SH7 backend checks as a real dependency,
/// unedited: `@vesper/codegen-base`.
#[test]
fn codegen_base_checks_over_its_backend_dependency() {
    let dir = support::repo_root().join("packages/vesper-codegen-base");
    if !dir.join("Loom.toml").is_file() {
        return;
    }
    let outcome = ffi::check_dir(&dir);
    assert!(outcome.ok, "{}", outcome.text);
}
