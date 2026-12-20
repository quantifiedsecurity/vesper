//! `vesper` (packages/vesper-cli) against the answers of the reference
//! compiler (the Rust compiler at the `rust-compiler-final` tag) on the
//! front-end commands.
//!
//! Stage B (Stage 2 built by itself, as `//:vesper-cli.wasm` is built) builds
//! `@vesper/cli` into a component, which runs in process under Wasmtime.
//! Each case runs with the same arguments in the repository root. An answer
//! that says the command is not in `vesper` yet is a decline; every other
//! answer must equal the recorded one byte for byte: exit status, stdout and
//! stderr (crates/vesper-stage2-gate/goldens/cli_front, format in
//! goldens/README.md). The check builds and runs no Rust compiler;
//! `record_cli_front_goldens` records the answers from a Rust `vesper`
//! (`VESPER_GOLDEN_RECORD`).
//!
//! The cases are every single-file `.ves` source under the corpus roots
//! (outside a package), as `check`, `check --json`, `lint` and `doc` (each
//! with and without `--json`), `forge check|expand|lean|migrate`,
//! `emit --emit cst` and `emit --emit interface` (with and without
//! `--package`), and each one with a syntax error appended. Beside them run
//! the option and usage cases of `lint`, `forge`, `doc` and `test`
//! ([`OPTION_CASES`], @vesper/cli-engine-commands), whose engines `vesper`
//! still refuses (also a decline), and the helper checks
//! (rewritten IR, tensor, eBPF, wasm, export refusals, `--tee`, verified
//! codegen, call modes, forge inputs, tool-facts), whose answers are the
//! `helper-*` families.
#[path = "support/forge_programs.rs"]
mod forge_programs;
#[path = "support/goldens.rs"]
mod goldens;
mod support;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use support::cli::Answer;
use support::*;

/// `vesper`, relative to the repository.
const CLI_PACKAGE: &str = "packages/vesper-cli";
const FRONT_RESET_SUCCESS: &str = "front_reset=ok";
const DOC_COMMAND: &str = "doc";
/// Memory estimates per concurrent worker for `cli_front` tiers (MiB).
const LIGHT_CASE_MIB: u64 = 512;
const PACKAGE_CASE_MIB: u64 = 3072;
const FORGE_CASE_MIB: u64 = 512;
const TOOL_FACTS_CASE_MIB: u64 = 512;
const WASM_BUILD_CASE_MIB: u64 = 1024;
const LEAN_EMIT_CASE_MIB: u64 = 512;

/// Process-wide shared `@vesper/cli` compiler and optional `.stage` sidecar log.
fn shared_cli() -> &'static (Compiler, Option<String>) {
    static CLI: OnceLock<(Compiler, Option<String>)> = OnceLock::new();
    CLI.get_or_init(|| {
        let dir = fresh("cli-front-cli");
        let built = build_cli_compiler(&dir, true);
        let _ = std::fs::remove_dir_all(&dir);
        built
    })
}
/// The unimplemented pass and backend messages of the CLI front end.
const PASS_NOT_YET: &str = "not yet in the Rust-free vesper (#2922)";
const BACKEND_NOT_YET: &str = "this command's backend is not yet in the Rust-free vesper (#2922)";
/// The rest of the CLI's message after a command name.
const COMMAND_NOT_YET: &str = ": not yet in the Rust-free vesper (#2831)";
/// The rest of the engine refusal after a command name.
const ENGINE_REFUSED: &str = "` is not available in the Rust-free vesper yet: its engine is still the Rust compiler's (#1996)";
/// Help, option and usage cases that run without an engine. The common CLI
/// help is printed directly and by compile commands. The command-specific
/// options are handled by @vesper/cli-engine-commands.
const OPTION_CASES: &[&[&str]] = &[
    &[],
    &["--help"],
    &["-h"],
    &["check", "--help"],
    &["check", "-h"],
    &["emit", "--help"],
    &["emit", "-h"],
    &["migrate", "--call-modes", "--help"],
    &["migrate", "--call-modes", "-h"],
    &["migrate", "--call-modes"],
    &["migrate", "--call-modes", "x.ves", "--bogus"],
    &["migrate", "--call-modes", "x.ves", "--write", "extra"],
    &["migrate", "--usage-modes", "--help"],
    &["migrate", "--usage-modes", "-h"],
    &["migrate", "--usage-modes"],
    &["migrate", "--usage-modes", "x.ves", "--bogus"],
    &["migrate", "--usage-modes", "x.ves", "--write", "extra"],
    &["lint", "--help"],
    &["lint", "-h"],
    &["lint", "--bogus"],
    &["lint", "a.ves", "b.ves"],
    &["lint", "--config"],
    &["forge", "--help"],
    &["forge"],
    &["forge", "--bogus"],
    &["forge", "expand"],
    &["forge", "check", "x.ves", "--policy"],
    &["doc", "--help"],
    &["doc", "--json", "--bogus"],
    &["doc", "--bogus"],
    &["doc", "store-olean"],
    &["doc", "missing.ves"],
    &["doc", "--json", "missing.ves"],
    &["test", "--help"],
    &["test", "--bogus"],
    &["test", "--bogus", "--json"],
    &["test", "--doc", "--mutate"],
    &["test", "--engines"],
    &["test", "--engines", "x"],
    &["test", "x.ves", "--engines", "all", "--mutate"],
    &["test", "--fuel"],
    &["test", "--fuel", "abc"],
    &["proof-audit", "--help"],
    &["proof-audit", "-h"],
    &["proof-audit"],
    &["proof-audit", "--bogus"],
    &["proof-audit", "--root"],
    &["proof-audit", "--root", "a", "--root", "b"],
    &["proof-audit", "--theorem"],
    &["proof-audit", "--theorem", "not a name"],
    &["proof-audit", "--allow-axiom"],
    &["proof-audit", "--allow-axiom", "not a name"],
    &["proof-audit", "--allow-axiom", "sorryAx"],
    &["proof-audit", "--lean"],
    &["proof-audit", "--lean", "a", "--lean", "b"],
    &["proof-audit", "--timeout"],
    &["proof-audit", "--timeout", "0"],
    &["proof-audit", "--timeout", "abc"],
    &["proof-audit", "--timeout", "301"],
    &[
        "proof-audit",
        "--theorem",
        "Vesper.Demo.ok",
        "--root",
        "no-such-dir",
    ],
    &["verify", "--refute"],
    &["verify", "--refute", "x.ves"],
    &["verify", "--refute", "--help"],
    &["verify", "x.ves", "--refute", "--fuel", "10"],
    &["check", "x.ves", "--tee"],
    &["emit", "x.ves", "--emit", "object", "--tee"],
    &["build", "--lib", "x.ves", "--tee"],
];
/// The directories whose single-file sources are cases.
const CORPUS_ROOTS: &[&str] = &["examples", "tests/fixtures"];
/// The directories whose package subdirectories are cases of the package
/// load: `check` loads the package first, and the driver reports a
/// manifest or I/O error of the load in Vesper.
const PACKAGE_ROOTS: &[&str] = &[
    "tests/fixtures/packages/reject",
    "tests/fixtures/packages/accept",
];
/// Repository packages that import `.vsys` libraries: their `check` must be
/// answered, not declined, and as the reference compiler answers it.
const VSYS_PACKAGES: &[&str] = &["packages/vesper-driver-engines", "packages/vesper-std/fs"];
/// Sources past this size are left out (the front end's display profile
/// prints them raw, which the syntax cases already cover).
const MAX_SOURCE_BYTES: u64 = 256 * 1024;
/// Appended to a source for its syntax-error case: an item that does not
/// parse.
const SYNTAX_ERROR: &str = "\nfn broken( {\n";
/// The floor on answered cases: at least this many cases must be answered
/// (not declined), all of them as the reference compiler answers. Raise it as
/// the front end grows.
const MIN_ANSWERED: usize = 20916;
/// Sources whose `emit --emit hir` the AST optimizer in Vesper rewrites to an
/// equal-cost term other than the reference compiler's (the `egg` extraction
/// order between equal-cost terms, which the Vesper search does not
/// emulate). Their stdout may differ from the reference compiler's; the exit
/// status and stderr may not.
const OPTIMIZE_EQUAL_COST_TIES: &[&str] = &[
    "examples/traits/shapes.ves",
    "tests/fixtures/bounded_generics/nested.ves",
    "tests/fixtures/native_handlers/shared_locals.ves",
    "tests/fixtures/wide_literals.ves",
];
/// The tensor programs `run` answers as the reference compiler does: none runs
/// (the AST optimizer annotates a `let` with the lowered `Tensor`, which the
/// re-check rejects, or the program has no `main`), so the answer is the
/// optimizer-validation or entry error; `build --lib` answers the same
/// validation error or the missing `pub fn`. Every valid fixture answers (8,
/// two commands each).
const TENSOR_FIXTURES: &str = "tests/fixtures/tensor_types";
const MIN_TENSOR_ANSWERS: usize = 16;
/// Libraries the export planner refuses, which `build --lib` answers before
/// any object is built (the local harness has no object backend): each is
/// answered in Rust's words (`ExportError`), one line per refused function in
/// name order.
const EXPORT_REFUSALS: &[(&str, &str)] = &[
    ("generic", "pub fn ident[T](in x: T) -> u64 { 1 }"),
    (
        "effect",
        "effect Tick { fn tick() -> u64; }\npub fn run() -> u64 eff [Tick] { Tick::tick() }",
    ),
    (
        "effect_two",
        "effect Tick { fn tick() -> u64; }\npub fn run() -> u64 eff [Tick] { Tick::tick() }\npub fn again() -> u64 eff [Tick] { Tick::tick() }",
    ),
    (
        "mixed",
        "effect Tick { fn tick() -> u64; }\npub fn a[T](in x: T) -> u64 { 1 }\npub fn b() -> u64 eff [Tick] { Tick::tick() }\npub fn c(g: fn(u64) -> u64) -> u64 { 1 }\nfn d() -> u64 { 1 }",
    ),
    (
        "labeled",
        "pub fn f() -> u64 eff [Fail[ArithOverflow]] { 1 }\neffect Tick { fn tick() -> u64; }\npub fn g() -> u64 eff [Tick] { Tick::tick() }",
    ),
    (
        "tensor_effect",
        "pub fn scale(t: Tensor[F32, [4]], u: Tensor[F32, [4]]) -> Tensor[F32, [4]] eff [Tensor] {\n    Tensor::add(t, u)\n}",
    ),
    (
        "tensor_generic",
        "pub fn project[M: dim, K: dim, N: dim](\n    x: Tensor[F32, [M, K]],\n    w: Tensor[F32, [K, N]]\n) -> Tensor[F32, [M, N]] eff [Tensor] {\n    Tensor::matmul(x, w)\n}",
    ),
    ("fn_param", "pub fn f(g: fn(u64) -> u64) -> u64 { 1 }"),
    (
        "fn_params",
        "pub fn f(g: fn(u64) -> u64, h: fn() -> u64) -> u64 { 1 }",
    ),
];
/// Every refusal above answers.
const MIN_EXPORT_REFUSALS: usize = 9;
/// The eBPF programs `build --target bpf` compiles.
const BPF_FIXTURES: &str = "tests/fixtures/ebpf_backend";
/// The programs of those fixtures `vesper` must build.
const MIN_BPF_ANSWERS: usize = 3;

/// The wasm backend's own fixtures and the target `build` compiles them for.
const WASM_FIXTURES: &str = "tests/fixtures/wasm_backend";
/// The Rust wasm backend's refusal of a construct it does not lower (an IR
/// operation, an integer `bit_xor`, `usize`, `u128`, ...), which the Vesper
/// backend does.
const RUST_WASM_UNSUPPORTED_OPERATION: &str = "wasm32-wasip2: unsupported ";
/// Sources whose component is run-equal, not byte-equal, to the Rust
/// backend's: the Vesper backend reclaims region memory and lowers runtime
/// sequence operations differently, so those modules compare by running
/// them. The build must still succeed with the
/// same output text.
const WASM_RUN_EQUAL_SOURCES: &[&str] = &[
    "tests/fixtures/regions/accounting.ves",
    "tests/fixtures/regions/aggregates.ves",
    "tests/fixtures/regions/commit_reclaim.ves",
    "tests/fixtures/regions/fault_bound.ves",
    "tests/fixtures/regions/linear_take.ves",
    "tests/fixtures/regions/nested_functions.ves",
    "tests/fixtures/regions/recursion.ves",
    "tests/fixtures/scoped_workers/parallel_sum.ves",
    "tests/fixtures/verified_codegen/region_exhausted.ves",
    "tests/fixtures/verified_codegen/region_fail.ves",
    "tests/fixtures/verified_codegen/regions.ves",
    "tests/fixtures/verified_codegen/syntax_pages.ves",
];
const WASM_TARGET: &str = "wasm32-wasip2";
/// Every this many corpus sources are built for wasm: the Vesper lowering
/// and component encoding run on the Stage 2 interpreter.
const WASM_CORPUS_STRIDE: usize = 1;
/// The target a library build names (the host triple is empty under WASI).
const LIB_TARGET: &str = "x86_64-unknown-linux-gnu";
/// A package with `.vsys` imports: `build --tee` refuses it as the reference
/// compiler does (a link and a measurement cannot run under WASI, so the
/// refusals are what the gate compares).
const VSYS_PACKAGE: &str = "crates/vesper-port-harness/tests/stage2_executable/vsys_stdout";
/// The package an `emit --emit interface` case exports under.
const INTERFACE_PACKAGE: &str = "@demo/corpus";
/// The programs `build --codegen verified` compiles.
const VERIFIED_FIXTURES: &str = "tests/fixtures/verified_codegen";
/// The programs of those fixtures `vesper` must build.
const MIN_VERIFIED_ANSWERS: usize = 21;
/// The `--codegen` flags that name no generator, or a refused combination.
const VERIFIED_FLAG_CASES: &[&[&str]] = &[
    &["--codegen", "bogus"],
    &["--codegen", "verified", "--tee"],
    &[
        "--codegen",
        "verified",
        "--target",
        "mips-unknown-linux-gnu",
    ],
];
/// The sources `migrate --call-modes` rewrites: the corpus files that
/// name plain call arguments, with their `inout` and `sink` markers removed,
/// and the shapes of src/migrate_commands.rs' own tests.
const CALL_MODE_SOURCES: &[&str] = &[
    "linear struct Ticket { id: u64 }
fn close(sink ticket: Ticket) -> u64 { let Ticket { id } = ticket; id }
fn add(inout n: u64, sink delta: u64) { n = n +% delta; }
fn main() -> u64 {
    let mut n = 0;
    let one = Ticket { id: 19 };
    let two = 2;
    add((n), two);
    close(/* owned */ (one)) +% close(Ticket { id: 21 }) +% n
}",
    "linear struct Ticket { id: u64 }
fn main() -> u64 {
    region r {
        let checkpoint = r.checkpoint();
        r.commit(checkpoint);
        let old = r.checkpoint();
        r.rewind(old);
        let ticket = Ticket { id: 42 };
        let boxed = r.box(ticket);
        let Ticket { id } = r.take(boxed);
        id
    }
}",
    "linear struct Ticket { id: u64 }
trait Redeem { fn redeem(sink self) -> u64; }
impl Redeem for Ticket {
    fn redeem(sink self) -> u64 { let Ticket { id } = self; id }
}
fn main() -> u64 { let ticket = Ticket { id: 42 }; ticket.redeem() }",
    "fn broken( {",
    "fn bad() -> u64 { true }",
];
/// At least this many call-mode cases answer as the reference compiler does and
/// change their source (a decline is not counted).
const MIN_CALL_MODE_REWRITES: usize = 20;
/// At least this many of them rewrite a module of a package.
const MIN_CALL_MODE_PACKAGE_REWRITES: usize = 3;
/// A package whose modules call each other with their markers missing.
const CALL_MODE_PACKAGE_MANIFEST: &str =
    "[package]\nname = \"@test/call-modes\"\nversion = \"0.1.0\"\nedition = \"2026\"\n";
const CALL_MODE_BROKEN_PACKAGES: &[(&str, &[(&str, &str)])] = &[
    // Another module does not parse.
    (
        CALL_MODE_PACKAGE_MANIFEST,
        &[
            ("src/main.ves", "fn main() -> u64 { 1 }"),
            ("src/broken.ves", "fn broken( -> u64 { 1 }"),
        ],
    ),
    // The checker refuses the merged module.
    (
        CALL_MODE_PACKAGE_MANIFEST,
        &[
            ("src/main.ves", "fn main() -> u64 { missing() }"),
            ("src/util.ves", "pub fn bump(inout n: u64) { n = n +% 1; }"),
        ],
    ),
    // The file itself does not parse.
    (
        CALL_MODE_PACKAGE_MANIFEST,
        &[("src/main.ves", "fn main() -> u64 { 1 +")],
    ),
];
const CALL_MODE_PACKAGE_MODULES: &[(&str, &str)] = &[
    (
        "src/main.ves",
        "use self::util::{bump, close, open};
fn main() -> u64 {
    let mut n = 0;
    bump(n);
    let ticket = open(21);
    close(ticket) +% n
}",
    ),
    (
        "src/util.ves",
        "pub linear struct Ticket { pub id: u64 }
pub fn open(id: u64) -> Ticket { Ticket { id: id } }
pub fn bump(inout n: u64) { n = n +% 1; }
pub fn close(sink ticket: Ticket) -> u64 { let Ticket { id } = ticket; id }
pub fn twice(inout n: u64) { bump(n); bump(n); }",
    ),
];
/// The source a `forge` input case reads: a valid macro source, so only the
/// input stages decide the answer.
const FORGE_SOURCE: &str = "tests/fixtures/source_macros/keep.ves";
/// A source the strict macro parse refuses (an attribute is outside the Tier 1
/// profile), with a span.
const FORGE_UNSUPPORTED_SOURCE: &str = "#[inline]\nfn main() -> i64 { 1 }\n";
/// An identifier longer than the identifier limit (256 bytes).
const FORGE_LONG_IDENTIFIER: usize = 300;
/// The most bytes a source or policy file may hold, and one more.
const FORGE_MAX_SOURCE_BYTES: usize = 131072;
const FORGE_MAX_POLICY_BYTES: usize = 65536;
/// Sources that `forge` binds, checks and derives itself: each outcome of the
/// stages after the macro parse, by name; the `macro_*` ones are expanded
/// first.
const FORGE_PLAIN_SOURCES: &[(&str, &str)] = &[
    ("plain_ok", "fn main() -> i64 { 42 }\n"),
    ("plain_blank", "\n\n  \n"),
    (
        "plain_types",
        "struct Point { x: i64, y: i64 }\nenum Shape { Dot, Line(i64) }\neffect Log { fn note(n: i64); }\nfn norm(p: Point) -> i64 { wrapping_add(p.x, p.y) }\nfn main() -> i64 eff [Log] { Log::note(1); norm(Point { x: 1, y: 2 }) }\n",
    ),
    (
        "plain_overflow",
        "fn add(a: i64, b: i64) -> i64 eff [Fail[ArithOverflow]] { a + b }\nfn main() -> i64 eff [Fail[ArithOverflow]] { add(1, 2) }\n",
    ),
    (
        "plain_quote",
        "fn main() -> String { \"a\\\"b\\n\\tc\\\\\" }\n",
    ),
    (
        "bind_reserved_fn",
        "fn Option() -> i64 { 1 }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "bind_reserved_wrapping",
        "fn wrapping_add(a: i64, b: i64) -> i64 { a }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "bind_duplicate_fn",
        "fn twice() -> i64 { 1 }\nfn twice() -> i64 { 2 }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "bind_type_fn",
        "struct taken { x: i64 }\nfn taken() -> i64 { 1 }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "bind_reserved_type",
        "struct u64 { x: i64 }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "bind_duplicate_type",
        "struct Twin { x: i64 }\nstruct Twin { y: i64 }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "bind_reserved_effect",
        "effect Option { fn f(); }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "bind_effect_type",
        "struct Same { x: i64 }\neffect Same { fn f(); }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "bind_effect_fn",
        "effect same { fn f(); }\nfn same() -> i64 { 1 }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "bind_duplicate_op",
        "effect E { fn f(); fn f(); }\nfn main() -> i64 { 1 }\n",
    ),
    ("check_unknown_type", "fn main(x: Absent) {}\n"),
    (
        "check_moved",
        "fn take(x: i64) {}\nfn bad(sink f: fn() -> i64) {\n    take(f());\n    take(f());\n}\n",
    ),
    (
        "check_two",
        "fn main() -> i64 { missing_one() + missing_two() }\n",
    ),
    ("syntax_body", "fn main() -> i64 { 1 + }\n"),
    (
        "derive_generic_data",
        "struct Pair[T] { a: T, b: T }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "derive_generic_fn",
        "fn same[T](sink x: T) -> T { x }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "derive_higher_order",
        "fn apply(sink f: fn @copy(i64) -> i64) -> i64 { 1 }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "derive_try",
        "fn first() -> Result[i64, i64] { Ok(1) }\nfn second() -> Result[i64, i64] { Ok(first()? + 1) }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "derive_handler",
        "fn risky(a: i64) -> i64 eff [Fail[i64]] { Fail::raise(a) }\nfn main() -> i64 {\n    handle Fail[i64] in { risky(1) } with {\n        return value => value,\n        raise(error, resume) => error,\n    }\n}\n",
    ),
    (
        "derive_closure",
        "fn apply(sink f: fn @copy(i64) -> i64, x: i64) -> i64 { f(x) }\nfn main() -> i64 { apply(|v| v, 1) }\n",
    ),
    (
        "derive_order",
        "fn zeta() -> i64 { Ok(1)? }\nfn alpha(sink f: fn @copy(i64) -> i64) -> i64 { 1 }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "macro_d01",
        r#"macro addone($x: expr) -> expr { quote { wrapping_add($x, 1) } }
fn main() -> i64 {
    let a = addone!(1);
    addone!(a)
}
"#,
    ),
    (
        "macro_d02",
        r#"macro addone($x: expr) -> expr { quote { wrapping_add($x, 1) } }
fn helper(in v: i64, in w: i64) -> i64 {
    let t = addone!(v);
    wrapping_add(t, w)
}
fn other() -> i64 { 7 }
fn main() -> i64 { helper(addone!(2), addone!(other())) }
"#,
    ),
    (
        "macro_d03",
        r#"macro pair($a: expr, $b: expr) -> expr { quote { ($a, $b) } }
fn main() -> (i64, String) { pair!(1, "two") }
"#,
    ),
    (
        "macro_d04",
        r#"macro pair($a: expr, $b: expr) -> expr { quote { ($b, $a) } }
fn main() -> (i64, i64) { pair!(1, true) }
"#,
    ),
    (
        "macro_d05",
        r#"fn broken() -> i64 { true }
macro keep($x: expr) -> expr { quote { $x } }
fn main() -> i64 { keep!(1) }
"#,
    ),
    (
        "macro_d06",
        r#"macro keep($x: expr) -> expr { quote { $x } }
fn main() -> i64 { keep!(keep!(1)) }
"#,
    ),
    (
        "macro_d07",
        r#"macro keep($x: expr) -> expr { quote { $x } }
fn main() -> i64 { keep!(wrapping_add(1, 2)) }
"#,
    ),
    (
        "macro_d08",
        r#"macro unused($x: expr) -> expr { quote { $x } }
fn main() -> i64 { 1 }
"#,
    ),
    (
        "macro_d09",
        r#"// before λ 🦀
macro k($x: expr) -> expr { quote { { let t = 5; wrapping_add(t, $x) } } }
fn f(in t: i64) -> i64 { k!(t) }
fn main() -> i64 { let t = 1; f(k!(t)) }
"#,
    ),
    (
        "macro_d10",
        r#"macro k($x: expr) -> expr { quote { $x } }
fn f(in x: i64, in y: i64) -> i64 { k!(y) }
fn main() -> i64 { f(1, 2) }
"#,
    ),
    (
        "macro_d11",
        r#"macro k() -> expr { quote { missing() } }
fn main() -> i64 { k!() }
"#,
    ),
    (
        "macro_d12",
        r#"macro k($x: expr) -> expr { quote { $x } }
fn main() -> i64 { k!(nothing) }
"#,
    ),
    (
        "macro_d13",
        r#"macro k($x: expr) -> expr { quote { wrapping_mul($x, $x) } }
fn main() -> i64 { let a = 3; let b = k!(a); let c = k!(b); c }
"#,
    ),
    (
        "macro_d14",
        r#"macro k($x: expr) -> expr { quote { wrapping_add($x, 1, 2) } }
fn main() -> i64 { k!(1) }
"#,
    ),
    (
        "macro_d15",
        r#"macro k($x: expr) -> expr { quote { { let a = $x; let b = a; wrapping_add(a, b) } } }
fn main() -> i64 { k!(4) }
"#,
    ),
    (
        "macro_d16",
        r#"macro k() -> expr { quote { () } }
fn main() { k!() }
"#,
    ),
    (
        "macro_d17",
        r#"copy struct P { x: i64 }
macro mk($x: expr) -> expr { quote { P { x: $x } } }
fn main() -> P { mk!(1) }
"#,
    ),
    (
        "macro_d18",
        r#"macro k($x: expr) -> expr { quote { $x } }
fn f(in x: i64) -> i64 eff [Fail[RuntimeError]] { x / 0 }
fn main() -> i64 { k!(f(1)) }
"#,
    ),
    (
        "macro_d19",
        r#"macro k($x: expr) -> expr { quote { wrapping_add($x, 1) } }
fn main() -> i64 {
    k!(  1  )
}

"#,
    ),
    (
        "macro_d20",
        r#"macro k($x: expr) -> expr { quote { wrapping_add($x, 1) } }
fn f(in a: i64) -> i64 { /* c */ k!( /* d */ a ) }
fn main() -> i64 { f(1) }
"#,
    ),
    (
        "macro_t001",
        r#"macro twice(/* slot */ $x: expr) -> expr { quote { wrapping_add(/* body */ $x, $x) } }
fn main() -> u64 { twice!(21) }
"#,
    ),
    (
        "macro_t002",
        r#"macro call()->expr{quote{helper()}} fn helper()->i64{42} fn target(in helper:i64)->i64{call!()} fn main()->i64{target(0)}
"#,
    ),
    (
        "macro_t003",
        r#"macro keep($x:expr)->expr{quote{$x}} fn target(in n:i64)->i64{let n=keep!(n);n} fn main()->i64{target(42)}
"#,
    ),
    (
        "macro_t004",
        r#"macro keep($x:expr)->expr{quote{$x}} fn target(in self:i64)->i64{keep!(self)}
"#,
    ),
    (
        "macro_t005",
        r#"macro fixed()->expr{quote{42}} fn target(in unused:i64)->i64{fixed!()}
"#,
    ),
    (
        "macro_t006",
        r#"linear struct Ticket{} macro keep($x:expr)->expr{quote{$x}} fn transfer(sink ticket:Ticket)->Ticket{keep!(ticket)} fn finish(sink ticket:Ticket)->i64{let Ticket{}=ticket;42} fn main()->i64{finish(transfer(Ticket{}))}
"#,
    ),
    (
        "macro_t007",
        r#"linear struct Ticket{} macro discard($x:expr)->expr{quote{42}} fn target(sink ticket:Ticket)->i64{discard!(ticket)}
"#,
    ),
    (
        "macro_t008",
        r#"macro keep($x:expr)->expr{quote{$x}} fn target(in n:i64,in n:i64)->i64{keep!(n)}
"#,
    ),
    (
        "macro_t009",
        r#"macro keep($x:expr)->expr{quote{$x}} fn target[T](in n:T)->T{keep!(n)}
"#,
    ),
    (
        "macro_t010",
        r#"copy struct Pair{x:i64} macro keep($x:expr)->expr{quote{$x}} fn target(in n.{x}:Pair)->i64{keep!(42)}
"#,
    ),
    (
        "macro_t011",
        r#"macro call($x:expr)->expr{quote{helper($x)}} fn helper(in x:i64)->i64 eff[Fail[ArithOverflow]]{wrapping_add(x,1)} fn target(in n:i64)->i64 eff[Fail[ArithOverflow]]{call!(n)}
"#,
    ),
    (
        "macro_t012",
        r#"macro keep($x:expr)->expr{quote{$x}} fn target(in n:i64)->i64{keep!(n)}
"#,
    ),
    (
        "macro_t013",
        r#"macro values()->expr{quote{({let helper=0;helper},helper())}} fn helper()->i64{42} fn target(in helper:i64)->(i64,i64){values!()}
"#,
    ),
    (
        "macro_t014",
        r#"macro keep($x:expr)->expr{quote{$x}} fn target()->(i64,i64){keep!(({let hidden=1;hidden},hidden))}
"#,
    ),
    (
        "macro_t015",
        r#"macro wrap($x:expr)->expr{quote{((helper($x),),())}} fn helper(in n:u64)->u64 eff[Fail[ArithOverflow]]{wrapping_add(n,1)} fn target(in n:u64)->((u64,),()) eff[Fail[ArithOverflow]]{wrap!(n)}
"#,
    ),
    (
        "macro_t016",
        r#"macro wrap($x:expr)->expr{quote{($x,)}} fn helper(in n:u64)->u64 eff[Fail[ArithOverflow]]{n+1} fn target(in n:u64)->(u64,) eff[Fail[ArithOverflow]]{wrap!(helper(n))}
"#,
    ),
    (
        "macro_t017",
        r#"linear struct Ticket{} macro build($x:expr)->expr{quote{($x,42)}} fn target(sink ticket:Ticket)->(Ticket,i64){build!(ticket)} fn consume(sink pair:(Ticket,i64))->i64{let (ticket,n)=pair;let Ticket{}=ticket;n} fn main()->i64{consume(target(Ticket{}))}
"#,
    ),
    (
        "macro_t018",
        r#"linear struct Ticket{} macro twice($x:expr)->expr{quote{($x,$x)}} fn target(sink ticket:Ticket)->(Ticket,Ticket){twice!(ticket)}
"#,
    ),
    (
        "macro_t019",
        r#"linear struct Ticket{} macro discard($x:expr)->expr{quote{()}} fn target(sink ticket:Ticket)->(){discard!(ticket)}
"#,
    ),
    (
        "macro_t020",
        r#"macro bad()->expr{quote{(true,42)}} fn target()->(i64,i64){bad!()}
"#,
    ),
    (
        "macro_t021",
        r#"macro values()->expr{quote{(0,1,2,3,4,5,6,7,8,42)}} fn target()->(i64,i64,i64,i64,i64,i64,i64,i64,i64,i64){values!()}
"#,
    ),
    (
        "macro_t022",
        r#"macro value()->expr{quote{((42,),())}} fn target()->((i64,),()){value!()}
"#,
    ),
    (
        "macro_t023",
        r#"macro v()->expr{quote{()}} fn target()->(){v!()}
"#,
    ),
    (
        "macro_t024",
        r#"macro v()->expr{quote{(42)}} fn target()->i64{v!()}
"#,
    ),
    (
        "macro_t025",
        r#"macro v()->expr{quote{(42,)}} fn target()->(i64,){v!()}
"#,
    ),
    (
        "macro_t026",
        r#"macro v()->expr{quote{(1,42)}} fn target()->(i64,i64){v!()}
"#,
    ),
    (
        "macro_t027",
        r#"macro v($x:expr)->expr{quote{($x,$x)}} fn target(in x:i64)->(i64,i64){v!(x)}
"#,
    ),
    (
        "macro_t028",
        r#"macro v($x:expr)->expr{quote{($x,)}} fn target(in x:(i64,i64))->((i64,i64),){v!(x)}
"#,
    ),
    (
        "macro_t029",
        r#"macro v()->expr{quote{({let helper=0;helper},helper())}} fn helper()->i64{42} fn target(in helper:i64)->(i64,i64){v!()}
"#,
    ),
    (
        "macro_t030",
        r#"macro v()->expr{quote{((1,2),())}} fn target()->((i64,i64),()){v!()}
"#,
    ),
    (
        "macro_t031",
        r#"macro bad($x: expr) -> expr {
    quote {
        wrapping_add($x, true)
    }
}
fn main() -> i64 {
    let n = 42;
    bad!(n)
}

"#,
    ),
    (
        "macro_t032",
        r#"macro keep($x: expr) -> expr {
    quote {
        $x
    }
}
fn other() -> i64 {
    true
}
fn main() -> i64 {
    let n = 42;
    keep!(n)
}

"#,
    ),
    (
        "macro_t033",
        r#"macro answer()->expr{quote{helper()}} fn helper()->i64{42} fn main()->i64{let helper=0;answer!()}
"#,
    ),
    (
        "macro_t034",
        r#"macro keep($x:expr)->expr{quote{$x}} fn main(){keep!({42;});}
"#,
    ),
    (
        "macro_t035",
        r#"effect Log{fn event();} macro event()->expr{quote{Log::event()}} fn main() eff[Log]{event!()}
"#,
    ),
    (
        "macro_he01",
        r#"macro k($x: expr) -> expr { quote { $x } }
fn main() -> i64 { k!(nothing) }
"#,
    ),
    (
        "macro_he02",
        r#"macro k($x: expr, $y: expr) -> expr { quote { add2($x, $y) } }
fn add2(a: i64, b: i64) -> i64 { a }
fn main() -> i64 { k!(one, two) }
"#,
    ),
    (
        "macro_he03",
        r#"macro k() -> expr { quote { missing() } }
fn main() -> i64 { k!() }
"#,
    ),
    (
        "macro_he04",
        r#"macro k() -> expr { quote { { let a = 1; a } } }
fn main() -> i64 { k!() }
"#,
    ),
    (
        "macro_he05",
        r#"macro k() -> expr { quote { zz } }
macro j() -> expr { quote { yy } }
fn main() -> i64 { k!() }
"#,
    ),
    (
        "macro_he06",
        r#"macro k($x: expr) -> expr { quote { $x } }
fn a() -> i64 { k!(first) }
fn b() -> i64 { k!(second) }
"#,
    ),
    (
        "macro_he07",
        r#"macro k($x: expr) -> expr { quote { { let q = $x; q } } }
fn main(a: i64) -> i64 { k!(a::b) }
"#,
    ),
    (
        "macro_he08",
        r#"macro k($x: expr) -> expr { quote { $x } }
fn main(a: i64) -> i64 { let b = k!(a); k!(c) }
"#,
    ),
    (
        "macro_he09",
        r#"macro k($x: expr) -> expr { quote { $x } }
fn main() -> i64 { k!(nope(1)) }
"#,
    ),
    (
        "macro_he10",
        r#"macro k() -> expr { quote { let } }
fn main() -> i64 { k!() }
"#,
    ),
    (
        "macro_hf01",
        r#"macro k($x: expr) -> expr { quote { { let t = $x; t } } }
fn __forge_local_0(a: i64) -> i64 { a }
fn main(x: i64) -> i64 { let y = k!(x); y }
"#,
    ),
    (
        "macro_hf02",
        r#"macro k($x: expr) -> expr { quote { { let t = $x; t } } }
fn main(x: i64) -> i64 { let __forge_local_0 = 1; let z = k!(__forge_local_0); z }
"#,
    ),
    (
        "macro_hf03",
        r#"macro k($x: expr) -> expr { quote { { let t = $x; t } } }
fn main(__forge_local_1: i64, b: i64) -> i64 { let __forge_local_0 = k!(b); __forge_local_1 }
"#,
    ),
    (
        "macro_hf04",
        r#"macro k($x: expr) -> expr { quote { { let t = $x; t } } }
fn main(a: i64, b: i64) -> i64 { let __forge_local_2 = k!(a); let __forge_local_0 = k!(b); __forge_local_2 }
"#,
    ),
    (
        "macro_iag01",
        r#"fn inc(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }
macro bump() -> expr { quote { inc(41) } }
fn main() -> u64 eff [Fail[ArithOverflow]] { bump!() }
"#,
    ),
    (
        "macro_iag02",
        r#"fn f(x: i64) -> i64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { x / 2 + 1 }
macro k() -> expr { quote { f(3) } }
fn main() -> i64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { k!() }
"#,
    ),
    (
        "macro_iag04",
        r#"fn inc(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }
macro k() -> expr { quote { { let a = inc(1); inc(a) } } }
fn main() -> u64 eff [Fail[ArithOverflow]] { k!() }
"#,
    ),
    (
        "macro_iag05",
        r#"fn inc(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }
macro k($x: expr) -> expr { quote { inc($x) } }
fn a() -> u64 eff [Fail[ArithOverflow]] { k!(1) }
fn b() -> u64 eff [Fail[ArithOverflow]] { let q = k!(2); k!(q) }
"#,
    ),
    (
        "macro_iag06",
        r#"fn neg(x: i64) -> i64 eff [Fail[ArithOverflow]] { -x }
macro k() -> expr { quote { neg(3) } }
fn main() -> i64 eff [Fail[ArithOverflow]] { k!() }
"#,
    ),
    (
        "macro_iag07",
        r#"fn inc(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }
fn two(x: u64) -> u64 eff [Fail[ArithOverflow]] { inc(inc(x)) }
macro k() -> expr { quote { two(3) } }
fn main() -> u64 eff [Fail[ArithOverflow]] { k!() }
"#,
    ),
    (
        "macro_iag09",
        r#"fn m(x: u64) -> u64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { x * 2 - 1 % 3 }
macro k() -> expr { quote { m(3) } }
fn main() -> u64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { k!() }
"#,
    ),
    (
        "macro_iah01",
        r#"fn d(x: u64, y: u64) -> u64 eff [Fail[RuntimeError]] { x / y }
macro k() -> expr { quote { d(4, 2) } }
fn main() -> u64 eff [Fail[RuntimeError]] { k!() }
"#,
    ),
    (
        "macro_iah02",
        r#"fn m(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }
fn l(x: u64) -> u64 eff [Fail[ArithOverflow]] { m(x) }
fn r(x: u64) -> u64 eff [Fail[ArithOverflow]] { m(x) }
fn top(x: u64) -> u64 eff [Fail[ArithOverflow]] { l(x); r(x) }
macro k() -> expr { quote { top(3) } }
fn main() -> u64 eff [Fail[ArithOverflow]] { k!() }
"#,
    ),
    (
        "macro_iah03",
        r#"fn a(x: u64) -> u64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { x + 1 }
fn b(x: u64) -> u64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { a(x) / x }
macro k() -> expr { quote { b(3) } }
fn main() -> u64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { k!() }
"#,
    ),
    (
        "macro_iah04",
        r#"fn a(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }
macro k($v: expr) -> expr { quote { a($v) } }
macro j() -> expr { quote { a(7) } }
fn one() -> u64 eff [Fail[ArithOverflow]] { k!(1) }
fn two() -> u64 eff [Fail[ArithOverflow]] { j!() }
"#,
    ),
    (
        "macro_iah05",
        r#"fn z(x: u64) -> u64 eff [Fail[RuntimeError]] { x / 0 }
macro k() -> expr { quote { z(3) } }
fn main() -> u64 eff [Fail[RuntimeError]] { k!() }
"#,
    ),
    (
        "macro_iah06",
        r#"fn s(x: u64) -> u64 eff [Fail[ArithOverflow]] { x - 1 }
macro k() -> expr { quote { { let a = s(2); let b = s(a); b } } }
fn main() -> u64 eff [Fail[ArithOverflow]] { k!() }
"#,
    ),
    (
        "macro_iah07",
        r#"fn s(x: u64) -> u64 eff [Fail[ArithOverflow]] { x * 1 }
macro k($x: expr) -> expr { quote { s($x) } }
fn main() -> u64 eff [Fail[ArithOverflow]] { k!(s(2)) }
"#,
    ),
    (
        "macro_iah09",
        r#"fn f(x: u64) -> u64 { x }
fn g(x: u64) -> u64 eff [Fail[ArithOverflow]] { f(x) + 1 }
macro k() -> expr { quote { g(0) } }
fn main() -> u64 eff [Fail[ArithOverflow]] { k!() }
"#,
    ),
    (
        "macro_iah10",
        r#"fn s(x: u64) -> u64 eff [Fail[RuntimeError]] { x % 7 / 2 }
macro k() -> expr { quote { s(2) } }
fn main() -> u64 { k!() }
"#,
    ),
    (
        "macro_iai01",
        r#"fn g(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }
fn f(x: u64, y: u64) -> u64 eff [Fail[RuntimeError]] { x / y }
fn top(x: u64) -> u64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { f(g(x), x) }
macro k() -> expr { quote { top(3) } }
fn main() -> u64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { k!() }
"#,
    ),
    (
        "macro_iai02",
        r#"fn a(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }
fn b(x: u64) -> u64 eff [Fail[ArithOverflow]] { x * 2 }
fn top(x: u64) -> u64 eff [Fail[ArithOverflow]] { b(a(x)) }
macro k() -> expr { quote { top(3) } }
fn main() -> u64 eff [Fail[ArithOverflow]] { k!() }
"#,
    ),
    (
        "macro_iai03",
        r#"fn a(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }
macro k($x: expr, $y: expr) -> expr { quote { { let p = a($x); a($y) } } }
fn main() -> u64 eff [Fail[ArithOverflow]] { k!(1, 2) }
fn other() -> u64 eff [Fail[ArithOverflow]] { k!(3, 4) }
"#,
    ),
    (
        "macro_iai04",
        r#"fn n(x: i64) -> i64 eff [Fail[ArithOverflow]] { 0 - x }
fn t(x: i64) -> i64 { x }
macro k() -> expr { quote { { let a = t(1); n(a) } } }
fn main() -> i64 eff [Fail[ArithOverflow]] { k!() }
"#,
    ),
    (
        "macro_ibo01",
        r#"// leading comment
fn helper(a: u64) -> u64 { a }

macro twice(
    $x: expr,
    $y: expr
) -> expr {
    quote {
        helper($x)
    }
}

// between
fn main() -> u64 {
    twice!(
        1,
        2
    )
}
"#,
    ),
    (
        "macro_ibo02",
        r#"macro  k ( $x : expr )  ->  expr  {  quote  {  wrapping_add( $x , 1 )  }  }
fn main() -> u64 { k!( 5 ) }"#,
    ),
    (
        "macro_ibo03",
        r#"macro k($x: expr) -> expr { quote { $x } } // trailing
/* block */ macro j() -> expr { quote { 1 } }
fn main() -> u64 { k!(j!()) }
"#,
    ),
    (
        "macro_ibo04",
        r#"macro a($x: expr, $y: expr, $z: expr) -> expr { quote { wrapping_add($x, wrapping_mul($y, $z)) } }
macro unused() -> expr { quote { 7 } }
fn f() -> u64 { a!(1, 2, 3) }
fn g() -> u64 { a!(4, 5, 6) }
"#,
    ),
    (
        "macro_ibo05",
        "macro k($x: expr) -> expr { quote { $x } }\r\nfn main() -> u64 { k!(1) }\r\n",
    ),
    (
        "macro_ibo06",
        r#"macro k() -> expr {
    quote {
        // inside comment
        1
    }
}
fn main() -> u64 { k!() }
"#,
    ),
    (
        "macro_ibm01",
        r#"fn f(x: i64) -> i64 eff [Fail[RuntimeError]] { x }
macro k() -> expr { quote { { let a = f(1); f(a) } } }
fn main() -> i64 eff [Fail[RuntimeError]] { k!() }
"#,
    ),
    (
        "macro_ibm02",
        r#"fn f(x: i64) -> i64 eff [Fail[RuntimeError]] { x }
macro k() -> expr { quote { f(1) } }
fn a() -> i64 eff [Fail[RuntimeError]] { k!() }
fn b() -> i64 eff [Fail[RuntimeError]] { k!() }
"#,
    ),
    (
        "macro_ibm03",
        r#"fn f(x: i64) -> i64 eff [Fail[RuntimeError], Fail[ArithOverflow]] { x }
macro k() -> expr { quote { f(1) } }
fn a() -> i64 eff [Fail[RuntimeError], Fail[ArithOverflow]] { k!() }
"#,
    ),
    (
        "macro_ibm04",
        r#"fn f(x: i64) -> i64 eff [Fail[RuntimeError]] { x }
macro k($y: expr) -> expr { quote { f($y) } }
fn a() -> i64 eff [Fail[RuntimeError]] { k!(f(2)) }
"#,
    ),
    (
        "macro_ibm05",
        r#"fn g(x: i64) -> i64 eff [Fail[RuntimeError]] { x }
fn f(x: i64) -> i64 eff [Fail[RuntimeError]] { g(x) }
macro k() -> expr { quote { f(1) } }
fn a() -> i64 eff [Fail[RuntimeError]] { k!() }
"#,
    ),
    (
        "macro_icp01",
        r#"fn safe() -> u64 { 1+1 } macro make() -> expr { quote { safe() } } fn main() -> u64 { make!() }
"#,
    ),
    (
        "macro_icp02",
        r#"fn s() -> u64 { 2 * 3 } macro make() -> expr { quote { s() } } fn main() -> u64 { make!() }
"#,
    ),
    (
        "macro_icp03",
        r#"fn s(x: u64) -> u64 eff [Fail[ArithOverflow]] { 1 + 2 + x } macro make() -> expr { quote { s(1) } } fn main() -> u64 eff [Fail[ArithOverflow]] { make!() }
"#,
    ),
    (
        "macro_icp04",
        r#"fn s(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 + 1 } macro make() -> expr { quote { s(1) } } fn main() -> u64 eff [Fail[ArithOverflow]] { make!() }
"#,
    ),
    (
        "macro_icp05",
        r#"fn s(x: u64) -> u64 eff [Fail[ArithOverflow]] { 1 + 2 * x } macro make() -> expr { quote { s(1) } } fn main() -> u64 eff [Fail[ArithOverflow]] { make!() }
"#,
    ),
    (
        "macro_icp06",
        r#"fn s() -> u64 { let a = 1 + 1; a } macro make() -> expr { quote { s() } } fn main() -> u64 { make!() }
"#,
    ),
    (
        "macro_icp09",
        r#"fn s() -> u64 { 8 / 2 } macro make() -> expr { quote { s() } } fn main() -> u64 { make!() }
"#,
    ),
    (
        "macro_idq01",
        r#"fn n() -> i64 { -1 } macro make() -> expr { quote { n() } } fn main() -> i64 { make!() }
"#,
    ),
    (
        "macro_idq02",
        r#"fn s() -> u8 eff [Fail[ArithOverflow]] { 200 + 200 } macro make() -> expr { quote { s() } } fn main() -> u8 eff [Fail[ArithOverflow]] { make!() }
"#,
    ),
    (
        "macro_idq03",
        r#"fn n(x: i64) -> i64 eff [Fail[ArithOverflow]] { -5 + x } macro make() -> expr { quote { n(2) } } fn main() -> i64 eff [Fail[ArithOverflow]] { make!() }
"#,
    ),
    (
        "macro_idq04",
        r#"fn s() -> u64 { 1 + 254 } macro make() -> expr { quote { s() } } fn main() -> u64 { make!() }
"#,
    ),
    (
        "macro_idq06",
        r#"fn s(x: i64) -> i64 eff [Fail[ArithOverflow]] { -x } macro make() -> expr { quote { s(2) } } fn main() -> i64 eff [Fail[ArithOverflow]] { make!() }
"#,
    ),
    (
        "macro_idq07",
        r#"fn s() -> i64 { let a = -7; a } macro make() -> expr { quote { s() } } fn main() -> i64 { make!() }
"#,
    ),
];
/// Input cases `vesper forge` must answer (not decline).
const MIN_FORGE_INPUT_ANSWERS: usize = 1388;
/// Differing answers printed in full before the rest are only counted.
const MAX_SHOWN: usize = 8;
/// The suite of the recorded answers (crates/vesper-stage2-gate/goldens/
/// cli_front), the families that are not a command shape, and the directory
/// under the scratch directory that holds the syntax-error copies.
const GOLDEN_SUITE: &str = "cli_front";
const OPTIONS_FAMILY: &str = "options";
const VSYS_FAMILY: &str = "vsys-packages";
const BROKEN_DIR: &str = "broken";
/// The families of the helper checks, in the suite's answers directory.
const FAMILY_REWRITTEN_IR: &str = "helper-rewritten-ir";
const FAMILY_TENSOR: &str = "helper-tensor";
const FAMILY_EXPORT_REFUSALS: &str = "helper-export-refusals";
const FAMILY_FORGE_INPUTS: &str = "helper-forge-inputs";
const FAMILY_DOC_JSON_INPUTS: &str = "helper-doc-json";
const FAMILY_TEE: &str = "helper-tee";
const FAMILY_VERIFIED: &str = "helper-verified";
/// The bootstrap's switch for the verified executable's result protocol:
/// `vesper` honours it, the reference compiler ignores it.
const VERIFIED_PROTOCOL_VARIABLE: &str = "VESPER_VERIFIED_PROTOCOL";
const VERIFIED_PROTOCOL_WORDS: &str = "words";
/// A program whose result does not fit an exit status, and that result.
const WORDS_PROGRAM: &str = "fn main() -> i64 { 123456789012 }\n";
const WORDS_RESULT: i64 = 123_456_789_012;
/// An exit status keeps one byte of a result.
const EXIT_STATUS_MASK: i64 = 0xff;
/// The mode of an executable file (`0o755`).
const EXECUTABLE_MODE: u32 = 0o755;
const FAMILY_CALL_MODES: &str = "helper-call-modes";
const FAMILY_TOOL_FACTS: &str = "helper-tool-facts";
/// The `chroma` cases whose facts hold a budget fallback (rows with no
/// answer: only the keys matter).
/// The answers of `tool-facts top`.
const FAMILY_TOOL_FACTS_TOP: &str = "helper-tool-facts-top";
const FAMILY_TOOL_FACTS_REFUSALS: &str = "helper-tool-facts-refusals";
/// A `build --target T` family is this prefix and T.
const FAMILY_BUILD_PREFIX: &str = "helper-build-";
/// Where the tool-facts syntax-error copies go under the scratch directory.
const TOOL_FACTS_BROKEN_DIR: &str = "tool-facts-broken";
/// Where the source lists of the `tool-facts lint` cases go under the
/// fixtures directory.
const TOOL_FACTS_LISTS_DIR: &str = "lint-lists";

/// The arguments of each case over one source path.
fn commands(path: &str) -> Vec<Vec<String>> {
    let s = |v: &[&str]| v.iter().map(|a| a.to_string()).collect();
    vec![
        s(&["check", path]),
        s(&["check", path, "--json"]),
        s(&["lint", path]),
        s(&["lint", "--json", path]),
        s(&[DOC_COMMAND, path]),
        s(&[DOC_COMMAND, "--json", path]),
        s(&["forge", "check", path]),
        s(&["forge", "expand", path]),
        s(&["forge", "lean", path]),
        s(&["forge", "migrate", path]),
        s(&["emit", path, "--emit", "cst"]),
        s(&["emit", path, "--emit", "hir"]),
        s(&["emit", path, "--emit", "hir", "--no-ast-opt"]),
        s(&["emit", path, "--emit", "ir"]),
        s(&["emit", path, "--emit", "ir", "--no-ast-opt"]),
        s(&["emit", path, "--emit", "ir", "--no-opt"]),
        s(&["emit", path, "--emit", "lean"]),
        s(&["emit", path, "--emit", "lean", "--no-ast-opt"]),
        s(&["emit", path, "--emit", "interface"]),
        s(&[
            "emit",
            path,
            "--emit",
            "interface",
            "--package",
            INTERFACE_PACKAGE,
        ]),
    ]
}

/// Whether `path` sits inside a package (a directory with a Loom.toml at
/// or above it, below the repository).
fn in_package(repo: &Path, path: &Path) -> bool {
    path.ancestors()
        .skip(1)
        .take_while(|d| d.starts_with(repo) && *d != repo)
        .any(|d| d.join("Loom.toml").is_file())
}

/// Read a test-data directory without dropping failed entries from the corpus.
fn fixture_entries(dir: &Path) -> impl Iterator<Item = std::fs::DirEntry> + '_ {
    std::fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("read fixture directory {}: {err}", dir.display()))
        .map(move |entry| {
            entry.unwrap_or_else(|err| panic!("read fixture entry in {}: {err}", dir.display()))
        })
}

/// Every single-file source under the corpus roots, relative to `repo`, in
/// path order.
fn corpus(repo: &Path) -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fixture_entries(dir) {
            let p = entry.path();
            let kind = entry
                .file_type()
                .unwrap_or_else(|err| panic!("stat fixture {}: {err}", p.display()));
            if kind.is_dir() || kind.is_symlink() && p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "ves") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    for root in CORPUS_ROOTS {
        walk(&repo.join(root), &mut files);
    }
    files.sort();
    files
        .into_iter()
        .filter(|p| !in_package(repo, p))
        .filter(|p| {
            p.metadata()
                .unwrap_or_else(|err| panic!("stat fixture {}: {err}", p.display()))
                .len()
                <= MAX_SOURCE_BYTES
        })
        .filter_map(|p| {
            p.strip_prefix(repo)
                .ok()
                .map(|r| r.to_string_lossy().replace('\\', "/"))
        })
        .collect()
}

/// The `.ves` files directly under `dir` (relative to `repo`), relative to
/// `repo` and sorted.
fn fixture_sources(repo: &Path, dir: &str) -> Vec<String> {
    let mut paths: Vec<String> = fixture_entries(&repo.join(dir))
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|x| x == "ves"))
        .map(|path| {
            path.strip_prefix(repo)
                .unwrap_or_else(|err| {
                    panic!("fixture {} outside the repository: {err}", path.display())
                })
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    paths.sort();
    paths
}

/// The arguments of each case over one package directory.
fn package_commands(path: &str) -> Vec<Vec<String>> {
    let s = |v: &[&str]| v.iter().map(|a| a.to_string()).collect();
    vec![
        s(&["check", path]),
        s(&["check", path, "--json"]),
        s(&["check", path, "--include-tests"]),
        s(&["emit", path, "--emit", "cst"]),
        s(&["emit", path, "--emit", "hir"]),
        s(&["emit", path, "--emit", "hir", "--no-ast-opt"]),
        s(&["emit", path, "--emit", "ir"]),
        s(&["emit", path, "--emit", "ir", "--no-ast-opt"]),
    ]
}

/// Every package directory directly under the package roots, relative to
/// `repo`, in path order.
fn package_dirs(repo: &Path) -> Vec<String> {
    let mut dirs = Vec::new();
    for root in PACKAGE_ROOTS {
        dirs.extend(
            fixture_entries(&repo.join(root))
                .map(|e| e.path())
                .filter(|p| p.join("Loom.toml").is_file()),
        );
    }
    dirs.sort();
    dirs.into_iter()
        .filter_map(|p| {
            p.strip_prefix(repo)
                .ok()
                .map(|r| r.to_string_lossy().replace('\\', "/"))
        })
        .collect()
}

#[test]
#[should_panic(expected = "read fixture directory")]
fn missing_cli_corpus_root_fails() {
    let dir = fresh("missing-cli-corpus-root");
    std::fs::remove_dir(&dir).unwrap();
    corpus(&dir);
}

#[cfg(windows)]
fn normalize_host_stderr(stderr: Vec<u8>) -> Vec<u8> {
    String::from_utf8(stderr)
        .map(|s| {
            s.replace('\\', "/")
                .replace(
                    "The system cannot find the path specified. (os error 3)",
                    "No such file or directory (os error 2)",
                )
                .into_bytes()
        })
        .unwrap_or_else(|e| e.into_bytes())
}

#[cfg(not(windows))]
fn normalize_host_stderr(stderr: Vec<u8>) -> Vec<u8> {
    stderr
}

fn reference(exe: &Path, args: &[String], cwd: &Path) -> Answer {
    let out = Command::new(exe)
        .env(
            support::cli::BUILD_UI_VARIABLE,
            support::cli::PLAIN_BUILD_UI,
        )
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("run {}: {e}", exe.display()));
    Answer {
        code: out.status.code().map_or(u64::MAX, |c| c as u64),
        stdout: out.stdout,
        stderr: normalize_host_stderr(out.stderr),
    }
}

fn show(answer: &Answer) -> String {
    format!(
        "exit {}\n--- stdout\n{}--- stderr\n{}",
        answer.code,
        String::from_utf8_lossy(&answer.stdout),
        String::from_utf8_lossy(&answer.stderr)
    )
}

/// Keep a rewrite that changes the emitted IR in the gate's required cases.
fn check_rewritten_ir(judge: &mut Judge) {
    let dir = judge.dir;
    std::fs::write(
        dir.join("rewritten-ir.ves"),
        "fn main() -> i64 { wrapping_add(40, 2) }\n",
    )
    .unwrap();
    assert_emitted_ir(judge, Path::new("rewritten-ir.ves"), &[]);

    // Name resolution qualifies the sibling before the optimizer folds its
    // body. Both modes must emit the reference IR, and it must change.
    let package = dir.join("rewritten-package");
    let src = package.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        package.join("Loom.toml"),
        "[package]\nname = \"@test/rewrite\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    std::fs::write(
        src.join("main.ves"),
        "use self::numbers::answer;\nfn main() -> i64 { answer() }\n",
    )
    .unwrap();
    std::fs::write(
        src.join("numbers.ves"),
        "pub fn answer() -> i64 { wrapping_add(40, 2) }\n",
    )
    .unwrap();
    let optimized = assert_emitted_ir(judge, Path::new("rewritten-package"), &[]);
    let original = assert_emitted_ir(judge, Path::new("rewritten-package"), &["--no-ast-opt"]);
    assert_ne!(optimized.stdout, original.stdout, "expected an AST rewrite");
    judge.assert_family("rewritten IR", FAMILY_REWRITTEN_IR, 0);
}

/// `run` and `build --lib` of each valid tensor fixture answer as the reference
/// compiler or decline.
fn check_tensor_programs(judge: &mut Judge) {
    let (repo, dir) = (judge.repo, judge.dir);
    for rel in fixture_sources(repo, TENSOR_FIXTURES) {
        let object = dir.join("tensor.o").to_string_lossy().into_owned();
        let commands = [
            vec![String::from("run"), rel.clone()],
            vec![
                String::from("build"),
                String::from("--lib"),
                rel.clone(),
                String::from("--target"),
                String::from(LIB_TARGET),
                String::from("-o"),
                object,
            ],
        ];
        for args in commands {
            judge.run(FAMILY_TENSOR, &args, repo, &Settle::default());
        }
    }
    judge.assert_family("tensor", FAMILY_TENSOR, MIN_TENSOR_ANSWERS);
}

/// `build --lib` of each [`EXPORT_REFUSALS`] library answers as the reference
/// compiler does.
fn check_export_refusals(judge: &mut Judge) {
    let dir = judge.dir;
    for (name, source) in EXPORT_REFUSALS {
        let file = format!("{name}.ves");
        std::fs::write(dir.join(&file), format!("{source}\n")).unwrap();
        let args = vec![
            String::from("build"),
            String::from("--lib"),
            file,
            String::from("--target"),
            String::from(LIB_TARGET),
            String::from("-o"),
            dir.join(format!("{name}.o")).to_string_lossy().into_owned(),
        ];
        judge.run(FAMILY_EXPORT_REFUSALS, &args, dir, &Settle::default());
    }
    judge.assert_family(
        "export refusal",
        FAMILY_EXPORT_REFUSALS,
        MIN_EXPORT_REFUSALS,
    );
}

/// The policy files `forge` reads, by name.
fn forge_policies(dir: &Path) -> Vec<(String, std::path::PathBuf)> {
    let valid = r#"{"schema":"vesper.forge.policy/1","macro_emits":[{"name":"keep","effects":["Fail"]}],"caller_ceiling":["Fail"]}"#;
    let many = |what: &str, n: usize| -> String {
        let names: Vec<String> = (0..n).map(|i| format!("\"e{i}\"")).collect();
        match what {
            "ceiling" => format!(
                r#"{{"schema":"vesper.forge.policy/1","caller_ceiling":[{}]}}"#,
                names.join(",")
            ),
            _ => format!(
                r#"{{"schema":"vesper.forge.policy/1","macro_emits":[{{"name":"m","effects":[{}]}}]}}"#,
                names.join(",")
            ),
        }
    };
    let macros: Vec<String> = (0..129)
        .map(|i| format!(r#"{{"name":"m{i}","effects":[]}}"#))
        .collect();
    let long = "x".repeat(FORGE_LONG_IDENTIFIER);
    let texts: Vec<(&str, String)> = vec![
        ("valid", valid.into()),
        ("minimal", r#"{"schema":"vesper.forge.policy/1"}"#.into()),
        ("spaced", "  {\n \"schema\" : \"vesper.forge.policy/1\" \n}\n".into()),
        ("schema", r#"{"schema":"other"}"#.into()),
        ("empty", String::new()),
        ("blank", " \n\t\n".into()),
        ("broken", r#"{"schema":"#.into()),
        ("unknown", r#"{"schema":"vesper.forge.policy/1","x":1}"#.into()),
        ("missing", "{}".into()),
        ("typed", r#"{"schema":1}"#.into()),
        ("dup_field", r#"{"schema":"vesper.forge.policy/1","schema":"vesper.forge.policy/1"}"#.into()),
        (
            "dup_macro",
            r#"{"schema":"vesper.forge.policy/1","macro_emits":[{"name":"a","effects":[]},{"name":"a","effects":[]}]}"#.into(),
        ),
        (
            "empty_macro",
            r#"{"schema":"vesper.forge.policy/1","macro_emits":[{"name":"","effects":[]}]}"#.into(),
        ),
        (
            "long_macro",
            format!(r#"{{"schema":"vesper.forge.policy/1","macro_emits":[{{"name":"{long}","effects":[]}}]}}"#),
        ),
        (
            "dup_grant",
            r#"{"schema":"vesper.forge.policy/1","caller_ceiling":["Fail","Fail"]}"#.into(),
        ),
        (
            "empty_grant",
            r#"{"schema":"vesper.forge.policy/1","caller_ceiling":[""]}"#.into(),
        ),
        (
            "macro_dup_grant",
            r#"{"schema":"vesper.forge.policy/1","macro_emits":[{"name":"a","effects":["E","E"]}]}"#.into(),
        ),
        ("many_ceiling", many("ceiling", 129)),
        ("many_effects", many("effects", 129)),
        ("many_macros", format!(r#"{{"schema":"vesper.forge.policy/1","macro_emits":[{}]}}"#, macros.join(","))),
        (
            "escaped",
            r#"{"schema":"vesper.forge.policy/1","caller_ceiling":["a\u00e9\n"]}"#.into(),
        ),
        ("array", "[]".into()),
        ("string", "\"x\"".into()),
    ];
    let mut out = Vec::new();
    for (name, text) in texts {
        let path = dir.join(format!("policy_{name}.json"));
        std::fs::write(&path, text).unwrap();
        out.push((name.to_string(), path));
    }
    let oversized = dir.join("policy_oversized.json");
    std::fs::write(
        &oversized,
        format!(
            r#"{{"schema":"vesper.forge.policy/1","caller_ceiling":["{}"]}}"#,
            "x".repeat(FORGE_MAX_POLICY_BYTES)
        ),
    )
    .unwrap();
    out.push(("oversized".into(), oversized));
    let bad_utf8 = dir.join("policy_utf8.json");
    std::fs::write(&bad_utf8, [b'{', 0xff, b'}']).unwrap();
    out.push(("utf8".into(), bad_utf8));
    out
}

/// The arguments of every `forge` input case, run in `dir` (the paths are
/// relative to it, or absolute).
fn forge_input_cases(repo: &Path, dir: &Path) -> Vec<Vec<String>> {
    let source = repo.join(FORGE_SOURCE).to_string_lossy().into_owned();
    let write = |name: &str, bytes: &[u8]| -> String {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    };
    let unsupported = write("unsupported.ves", FORGE_UNSUPPORTED_SOURCE.as_bytes());
    let empty = write("empty.ves", b"");
    let utf8 = write("utf8.ves", &[b'f', b'n', b' ', 0xff]);
    let long_ident = write(
        "long_ident.ves",
        format!(
            "fn {}() -> i64 {{ 1 }}\n",
            "a".repeat(FORGE_LONG_IDENTIFIER)
        )
        .as_bytes(),
    );
    let limit = write("limit.ves", " ".repeat(FORGE_MAX_SOURCE_BYTES).as_bytes());
    let over = write(
        "over.ves",
        " ".repeat(FORGE_MAX_SOURCE_BYTES + 1).as_bytes(),
    );
    let sugar = write(
        "sugar.ves",
        b"sugar s: call { rule (s!()) => {1} }\nfn main() -> i64 { 1 }\n",
    );
    let plain: Vec<String> = FORGE_PLAIN_SOURCES
        .iter()
        .map(|(name, text)| write(&format!("{name}.ves"), text.as_bytes()))
        .collect();
    let directory = dir.to_string_lossy().into_owned();
    let missing = dir.join("missing.ves").to_string_lossy().into_owned();
    let link = dir.join("link.ves");
    let _ = std::fs::remove_file(&link);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&source, &link).unwrap();
    let link = link.to_string_lossy().into_owned();
    let mut cases: Vec<Vec<String>> = Vec::new();
    let mut add = |action: &str, rest: &[&str]| {
        let mut args = vec![String::from("forge"), String::from(action)];
        args.extend(rest.iter().map(|a| a.to_string()));
        cases.push(args);
    };
    for action in ["check", "expand", "lean", "migrate"] {
        for input in [
            &unsupported,
            &empty,
            &utf8,
            &long_ident,
            &limit,
            &over,
            &sugar,
            &directory,
            &missing,
            &link,
            &source,
        ] {
            add(action, &[input]);
        }
        for input in &plain {
            add(action, &[input]);
            add(action, &[input, "--package", "@demo/forged"]);
        }
        add(action, &[&source, "--package", ""]);
        add(action, &[&unsupported, "--package", ""]);
        add(action, &[&source, "--package", &"p".repeat(256)]);
        add(action, &[&source, "--package", "@demo/forged"]);
        add(action, &[&unsupported, "--package", "@demo/forged"]);
        for (_, policy) in forge_policies(dir) {
            let policy = policy.to_string_lossy().into_owned();
            add(action, &[&source, "--policy", &policy]);
            add(action, &[&unsupported, "--policy", &policy]);
        }
        add(action, &[&source, "--policy", &missing]);
        add(action, &[&source, "--policy", &directory]);
        add(action, &[&missing, "--policy", &missing]);
    }
    cases
}

/// `forge` of the input-stage cases answers as the reference compiler does, or
/// declines.
fn check_forge_inputs(judge: &mut Judge) {
    let (repo, dir) = (judge.repo, judge.dir);
    let work = dir.join("forge-inputs");
    std::fs::create_dir_all(&work).unwrap();
    let all_cases = forge_input_cases(repo, &work);
    if let Some(cli) = judge.cli {
        let workers = gate_worker_count(FORGE_CASE_MIB);
        let answers = run_parallel(&all_cases, workers, |_, args| {
            let mut argv = vec!["vesper".to_string()];
            argv.extend(args.iter().cloned());
            cli.prepared
                .answer(&argv, repo)
                .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"))
        });
        for (args, answer) in all_cases.into_iter().zip(answers) {
            judge.settle_answer(FAMILY_FORGE_INPUTS, &args, answer, &Settle::default());
        }
    } else {
        for args in all_cases {
            judge.run(FAMILY_FORGE_INPUTS, &args, repo, &Settle::default());
        }
    }
    eprintln!(
        "forge inputs: {} answered, {} declined",
        judge.answered(FAMILY_FORGE_INPUTS),
        judge
            .declined
            .get(FAMILY_FORGE_INPUTS)
            .copied()
            .unwrap_or(0)
    );
    judge.assert_family("forge input", FAMILY_FORGE_INPUTS, MIN_FORGE_INPUT_ANSWERS);
}

/// The actions every forge program runs.
const FORGE_ACTIONS: [&str; 4] = ["check", "expand", "lean", "migrate"];
/// The family of the macro programs of the root forge tests.
const FAMILY_FORGE_PROGRAMS: &str = "helper-forge-programs";
/// Program cases `vesper forge` must answer (not decline).
const MIN_FORGE_PROGRAM_ANSWERS: usize = 284;

/// The arguments of every `forge` case over the macro programs of the root
/// forge tests ([`forge_programs`]), run in `dir`: each program under the
/// default policy and under each of its grants.
fn forge_program_cases(dir: &Path) -> Vec<Vec<String>> {
    let write = |name: &str, text: &str| -> String {
        let path = dir.join(name);
        std::fs::write(&path, text.as_bytes()).unwrap();
        path.to_string_lossy().into_owned()
    };
    let deep = forge_programs::deep_program();
    let mut programs: Vec<(String, String, &[forge_programs::Grant])> = forge_programs::PROGRAMS
        .iter()
        .map(|p| (p.name.to_string(), p.source.to_string(), p.grants))
        .collect();
    programs.push(("tuples_deep_nesting".into(), deep, &[]));
    let mut cases = Vec::new();
    for (name, source, grants) in &programs {
        let path = write(&format!("{name}.ves"), source);
        for action in FORGE_ACTIONS {
            cases.push(vec!["forge".to_string(), action.to_string(), path.clone()]);
        }
        for grant in *grants {
            let policy = write(
                &format!("{name}.{}.policy.json", grant.label),
                &forge_programs::policy_text(grant),
            );
            for action in FORGE_ACTIONS {
                cases.push(vec![
                    "forge".to_string(),
                    action.to_string(),
                    path.clone(),
                    "--policy".to_string(),
                    policy.clone(),
                ]);
            }
        }
    }
    cases
}

/// `forge` over the macro programs of the root forge tests answers as the
/// reference compiler did, or declines.
fn check_forge_programs(judge: &mut Judge) {
    let (repo, dir) = (judge.repo, judge.dir);
    let work = dir.join("forge-programs");
    std::fs::create_dir_all(&work).unwrap();
    let all_cases = forge_program_cases(&work);
    if let Some(cli) = judge.cli {
        let workers = gate_worker_count(FORGE_CASE_MIB);
        let answers = run_parallel(&all_cases, workers, |_, args| {
            let mut argv = vec!["vesper".to_string()];
            argv.extend(args.iter().cloned());
            cli.prepared
                .answer(&argv, repo)
                .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"))
        });
        for (args, answer) in all_cases.into_iter().zip(answers) {
            judge.settle_answer(FAMILY_FORGE_PROGRAMS, &args, answer, &Settle::default());
        }
    } else {
        for args in all_cases {
            judge.run(FAMILY_FORGE_PROGRAMS, &args, repo, &Settle::default());
        }
    }
    eprintln!(
        "forge programs: {} answered, {} declined",
        judge.answered(FAMILY_FORGE_PROGRAMS),
        judge
            .declined
            .get(FAMILY_FORGE_PROGRAMS)
            .copied()
            .unwrap_or(0)
    );
    judge.assert_family(
        "forge program",
        FAMILY_FORGE_PROGRAMS,
        MIN_FORGE_PROGRAM_ANSWERS,
    );
}

/// Standalone reports exercising documentation metadata and diagnostics.
/// Both HTML and JSON answers are pinned for every input.
const DOC_JSON_SOURCES: &[(&str, &str)] = &[
    (
        "scalars",
        "fn zeta(x: u64, unused: u32) -> u64 {\n    let x = wrapping_add(x, 1);\n    x ^ 3\n}\nfn alpha(a: i32, b: i32) -> bool {\n    if a < b { true } else { a == b }\n}\nfn mid(flag: bool, n: u8) -> u8 {\n    match n {\n        0 => 1,\n        k => if flag { k & 1 } else { k | 2 },\n    }\n}\nfn caller(a: u64) -> u64 {\n    zeta(a, 1) ^ zeta(a, 2)\n}\nfn looped(a: u32) -> u32 {\n    let mut t = a;\n    loop {\n        if t > 10 { break t; }\n        t = wrapping_add(t, 1);\n    }\n}\nfn floats(a: f64, b: f64) -> bool {\n    a < b\n}\n",
    ),
    ("identity", "fn id(x: u8) -> u8 { x }\n"),
    (
        "checked",
        "fn add(a: u64, b: u64) -> u64 eff [Fail[ArithOverflow]] {\n    a + b\n}\nfn bump(inout n: u64) -> u64 eff [Fail[ArithOverflow]] {\n    n += 1;\n    n\n}\nfn twice(inout n: u64) -> u64 eff [Fail[ArithOverflow]] {\n    bump(inout n);\n    bump(inout n)\n}\nfn take(sink x: u64) -> u64 {\n    x\n}\nfn pass_on(sink x: u64) -> u64 {\n    take(x)\n}\nfn unit() {}\nfn pick[T: mod copy](a: T, b: T, first: bool) -> T {\n    if first { a } else { b }\n}\nfn keep[T: mod affine](sink a: T) -> T {\n    a\n}\nfn len_of(s: Slice[u8]) -> u64 {\n    1\n}\nfn seq(s: ChunkSeq[u32]) -> u64 {\n    2\n}\nfn neg(a: i64) -> i64 eff [Fail[ArithOverflow]] {\n    -a\n}\nfn quiet() -> u64 eff [Fail[RuntimeError]] {\n    1\n}\nfn pairs(p: (u32, bool), q: ()) -> (u32, bool) {\n    p\n}\nfn raising(a: u64) -> u64 eff [Fail[RuntimeError]] {\n    Fail::raise(RuntimeError::DivisionByZero)\n}\n",
    ),
    (
        "callers",
        "fn a(x: u64) -> u64 { x }\nfn b(x: u64) -> u64 { a(x) }\nfn c(x: u64) -> u64 eff [Fail[ArithOverflow]] { b(x) + a(x) }\nfn d(x: u64) -> u64 eff [Fail[ArithOverflow]] { a(x) }\n",
    ),
    (
        "handled",
        "fn divide(divisor: i64) -> i64 eff [Fail[RuntimeError]] {\n    84 / divisor\n}\n\nfn main() -> i64 {\n    handle Fail[RuntimeError] in {\n        divide(0)\n    } with {\n        return value => value,\n        raise(error, _) => match error {\n            RuntimeError::DivisionByZero => 42,\n            RuntimeError::IndexOutOfBounds => 0,\n        },\n    }\n}\n",
    ),
    (
        "with_struct",
        "struct Point { x: i64, y: i64 }\nfn origin() -> i64 { 0 }\n",
    ),
    ("docs", "/// The answer.\nfn answer() -> i64 { 42 }\n"),
    (
        "docs_attach",
        "//! Mod docs\n//!   indented\n\n/// The answer.\n/// Second   line.\nfn answer() -> i64 { 42 }\n\n/// Other.\n\nfn other(x: u64) -> u64 { x }\n\n// plain\n/// after plain\nfn third() -> i64 { 1 }\n\n/// before code\n/// ////\n//// four\n/// last\nfn fourth() -> i64 { 2 }\n///\nfn fifth() -> i64 { 3 }\n",
    ),
    (
        "docs_late_module",
        "fn first() -> i64 { 1 }\n//! late module doc\n/// mid\nfn second() -> i64 { 2 }\n/// trailing doc at eof\n",
    ),
    (
        "docs_escapes",
        "/* block */\n/// after block\nfn a() -> i64 { 1 }\n/// tab\there\n/// quote \" back \\ end\nfn b(x: u8) -> u8 { x }\n",
    ),
    ("docs_module_only", "//! only module\nfn a() -> i64 { 1 }\n"),
    ("docs_link", "/// has [link]\nfn a() -> i64 { 1 }\n"),
    ("docs_unicode", "/// caf\u{e9}\nfn a() -> i64 { 1 }\n"),
    (
        "types_order",
        "struct Zed { a: u8 }\nenum Alpha { A, B }\nstruct Mid { b: u8, a: u8 }\nfn zz() -> i64 { 0 }\nfn aa() -> i64 { 0 }\n",
    ),
    (
        "types_docs",
        "/// A shape.\nenum Shape { Circle(f64), Rect { w: u32, h: u32 }, Empty }\n/// Pair docs\n/// more\ncopy struct Pair { a: i32, b: bool }\nfn origin() -> i64 { 0 }\n",
    ),
    (
        "types_wide",
        "struct Empty {}\nstruct W { a: u128, b: u8, c: i128 }\nstruct U { a: () , z: usize}\n",
    ),
    (
        "types_cache_lines",
        "struct Big { a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u8 }\nstruct Wide { a: i128, b: i128, c: i128, d: i128, e: i128 }\nenum E { X(u8, u8, u8), Y }\n",
    ),
    (
        "types_modes",
        "//! m\n/// d\nenum Color { Red, Green, Blue }\n\n/// k\nstruct P { x: f32, y: f32, ok: bool }\nfn dist(a: f32, b: f32) -> f32 { a }\n",
    ),
    ("types_only", "struct Only { a: u8 }\n"),
    (
        "types_variant_names",
        "struct Same { a: u8 }\nenum Other { Same { a: u8 }, B(bool) }\nfn f(x: u8) -> u8 { x }\n",
    ),
    (
        "types_nested",
        "struct Inner { a: u8 }\nstruct Outer { i: Inner }\nfn f() -> i64 { 0 }\n",
    ),
    (
        "types_linear",
        "linear struct L { a: u8 }\nfn f() -> i64 { 0 }\n",
    ),
    (
        "types_generic",
        "struct G[T] { a: T }\nfn f() -> i64 { 0 }\n",
    ),
    (
        "effects_plain",
        "effect Plain {\n    fn a() -> bool;\n}\nfn main() -> i64 { 1 }\n",
    ),
    (
        "effects_sorted_docs",
        "effect Zed { fn z(x: u8, y: i64) -> u8; fn a() -> bool; }\nlinear effect Tok { fn take() -> i64; }\n/// docs\neffect Plain {\n    /// op docs\n    fn a() -> bool;\n}\nfn work(x: u64) -> u64 eff [Plain, Fail[ArithOverflow]] { Plain::a(); x + 1 }\nfn idle(x: u64) -> u64 eff [Plain] { x }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "effects_linear_handled",
        "linear effect Counter {\n    fn next() -> i64;\n}\n\nfn tick() -> i64 eff [Counter] { Counter::next() }\n\nfn main() -> i64 {\n    handle Fail[ArithOverflow] in {\n        handle Counter state counter = 0 in {\n            tick() + Counter::next()\n        } with {\n            return (value, counter) => value + counter,\n            next(counter, resume) => resume(counter, wrapping_add(counter, 1)),\n        }\n    } with {\n        return value => value,\n        raise(overflow, resume) => -1,\n    }\n}\n",
    ),
    (
        "effects_handled_row",
        "effect Log { fn put(x: u32) -> bool; }\nfn emit(x: u32) -> bool eff [Log] { Log::put(x) }\nfn twice(x: u32) -> bool eff [Log] { emit(x); emit(x) }\nfn quiet(x: u32) -> bool { handle Log in { twice(x) } with { return v => v, put(x, resume) => resume(true) } }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "effects_row_order",
        "effect A { fn a() -> bool; }\neffect B { fn b(x: u8) -> u8; }\nfn both() -> u8 eff [B, A] { A::a(); B::b(1) }\nfn only_b() -> u8 eff [B, A] { B::b(2) }\n",
    ),
    (
        "effects_name_clash",
        "effect A { fn a() -> bool; }\nfn a() -> i64 { 1 }\nstruct A { x: u8 }\n",
    ),
    (
        "effects_generic",
        "effect G[T] { fn g(x: T) -> bool; }\nfn main() -> i64 { 1 }\n",
    ),
    ("effects_only", "effect Only { fn go(x: u8) -> u8; }\n"),
    (
        "effects_alloc_row",
        "effect Alloc { fn alloc() -> i64; }\nfn f() -> i64 eff [Alloc] { Alloc::alloc() }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "effects_cancel_row",
        "effect Cancel { fn check() -> bool; }\nfn f() -> bool eff [Cancel] { Cancel::check() }\nfn main() -> i64 { 1 }\n",
    ),
    (
        "effects_local_handle",
        "effect E { fn op(x: u64) -> u64; }\nstruct S { a: u8 }\nfn f(v: u64) -> u64 eff [E] { let x = E::op(v); handle E in { E::op(2) } with { return r => r, op(x, resume) => resume(x) } }\n",
    ),
];
const DOC_JSON_MODES: [bool; 2] = [true, false];

/// Both modes of every documentation helper must match the recorded bytes.
fn check_doc_json(judge: &mut Judge) {
    let (repo, dir) = (judge.repo, judge.dir);
    let work = dir.join("doc-json");
    std::fs::create_dir_all(&work).unwrap();
    for (name, text) in DOC_JSON_SOURCES {
        let path = work.join(format!("{name}.ves"));
        std::fs::write(&path, text).unwrap();
        for json in DOC_JSON_MODES {
            let mut args = vec![String::from(DOC_COMMAND)];
            if json {
                args.push(String::from("--json"));
            }
            args.push(path.to_string_lossy().into_owned());
            judge.run(FAMILY_DOC_JSON_INPUTS, &args, repo, &Settle::default());
        }
    }
    eprintln!(
        "doc json: {} answered, {} declined",
        judge.answered(FAMILY_DOC_JSON_INPUTS),
        judge
            .declined
            .get(FAMILY_DOC_JSON_INPUTS)
            .copied()
            .unwrap_or(0)
    );
    judge.assert_family(
        "doc json",
        FAMILY_DOC_JSON_INPUTS,
        DOC_JSON_SOURCES.len() * DOC_JSON_MODES.len(),
    );
}

/// `build --tee` of a package with `.vsys` imports is refused as the reference
/// compiler refuses it, and builds nothing.
fn check_tee_refusals(judge: &mut Judge) {
    let (repo, dir) = (judge.repo, judge.dir);
    let args = vec![
        String::from("build"),
        String::from(VSYS_PACKAGE),
        String::from("--tee"),
        String::from("--target"),
        String::from(LIB_TARGET),
        String::from("-o"),
        dir.join("tee.out").to_string_lossy().into_owned(),
    ];
    let answer = judge.run(FAMILY_TEE, &args, repo, &Settle::default());
    assert!(
        answer.is_some() || !judge.checking(),
        "vesper {args:?} declined"
    );
    judge.assert_family("tee refusal", FAMILY_TEE, 1);
    assert!(
        !dir.join("tee.out").exists() && !dir.join("tee.vesper.o").exists(),
        "a refused --tee build left files behind"
    );
}

/// Sources `build --target bpf` rejects with diagnostics: a syntax error and
/// a type error, each answered with the diagnostics' count and codes as the
/// reference compiler words them.
const BPF_REJECTS: &[(&str, &str)] = &[
    ("syntax.ves", "fn main( -> i64 { 0 }\n"),
    (
        "type.ves",
        "fn main() -> i64 {\n    let flag: bool = 1;\n    0\n}\n",
    ),
];
/// Programs outside the eBPF subset (tests/ebpf_backend.rs, one per rule):
/// each follows `BPF_PRELUDE` and is refused with the backend's typed error.
const BPF_PRELUDE: &str = "copy enum XdpAction { Aborted, Drop, Pass, Tx, Redirect }
copy enum BpfMapKind { Hash, Array, PerCpuHash, PerCpuArray, LruHash }
copy struct BpfMapSpec { kind: BpfMapKind, max_entries: u32 }
effect Packet { fn load_u8(offset: u32) -> Option[u8]; }
";
/// Programs with items beyond the top level that the backend compiles
/// (their spans reach the object's line table): each follows `BPF_PRELUDE`.
const BPF_ACCEPTED: &[(&str, &str)] = &[(
    "method.ves",
    r#"copy struct Holder { n: u32 }
impl Holder {
    fn bump(x: u32) -> u32 { wrapping_add(x, 1) }
}
fn main() -> XdpAction { if Holder::bump(1) == 2 { XdpAction::Pass } else { XdpAction::Drop } }"#,
)];
/// The accepted programs `vesper` must build.
const MIN_BPF_ACCEPTED_ANSWERS: usize = 1;
const BPF_OUT_OF_SUBSET: &[(&str, &str)] = &[
    (
        "method_generic.ves",
        r#"copy struct Holder { n: u32 }
impl Holder {
    fn pick[T](sink x: T) -> T { x }
}
fn main() -> XdpAction { if Holder::pick(1) == 1 { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
    (
        "method_recursion.ves",
        r#"copy struct Holder { n: u32 }
impl Holder {
    fn depth(n: u32) -> u32 { if n == 0 { 0 } else { wrapping_add(Holder::depth(wrapping_sub(n, 1)), 1) } }
}
fn main() -> XdpAction { if Holder::depth(3) == 3 { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
    ("reject_00.ves", r#"fn main() -> u64 { 0 }"#),
    (
        "reject_01.ves",
        r#"fn main(x: u32) -> XdpAction { XdpAction::Pass }"#,
    ),
    (
        "reject_02.ves",
        r#"fn other() -> XdpAction { XdpAction::Pass }
fn helper() -> u64 { 1 }"#,
    ),
    (
        "reject_03.ves",
        r#"fn depth(n: u32) -> u32 { if n == 0 { 0 } else { wrapping_add(depth(wrapping_sub(n, 1)), 1) } }
             fn main() -> XdpAction { if depth(3) == 3 { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
    (
        "reject_04.ves",
        r#"fn even(n: u32) -> bool { if n == 0 { true } else { odd(wrapping_sub(n, 1)) } }
             fn odd(n: u32) -> bool { if n == 0 { false } else { even(wrapping_sub(n, 1)) } }
             fn main() -> XdpAction { if even(4) { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
    (
        "reject_05.ves",
        r#"fn bump(x: u32) -> u32 eff [Fail[ArithOverflow]] { x + 1 }
             fn main() -> XdpAction eff [Fail[ArithOverflow]] { if bump(1) == 2 { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
    (
        "reject_06.ves",
        r#"fn adder(sink k: u32) -> fn @copy (u32) -> u32 { | v | wrapping_add(v, k) }
             fn main() -> XdpAction { let f = adder(1); if f(1) == 2 { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
    (
        "reject_07.ves",
        r#"effect Tick { fn tick() -> u32; }
             fn main() -> XdpAction {
                 let n = handle Tick in { Tick::tick() } with { return value => value, tick(resume) => resume(1), };
                 if n == 1 { XdpAction::Pass } else { XdpAction::Drop }
             }"#,
    ),
    (
        "reject_08.ves",
        r#"copy struct Pair { a: u32, b: u32 }
             fn sum(p: Pair) -> u32 { wrapping_add(p.a, p.b) }
             fn main() -> XdpAction { let p = Pair { a: 1, b: 2 }; if sum(p) == 3 { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
    (
        "reject_09.ves",
        r#"effect Clock { fn tick() -> u64; fn reset(a: u32, b: u32, c: u32) -> Unit; }
             fn main() -> XdpAction eff [Clock] { if Clock::tick() == 0 { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
    (
        "reject_10.ves",
        r#"effect Seen { fn lookup(key: u32) -> Option[u64]; }
             fn main() -> XdpAction eff [Seen] { match Seen::lookup(1) { Some(_) => XdpAction::Drop, None => XdpAction::Pass } }"#,
    ),
    (
        "reject_11.ves",
        r#"effect Hits { fn add(key: u32, delta: u8) -> Unit; }
             fn hits_map() -> BpfMapSpec { BpfMapSpec { kind: BpfMapKind::Array, max_entries: 4 } }
             fn main() -> XdpAction eff [Hits] { Hits::add(0, 1); XdpAction::Pass }"#,
    ),
    (
        "reject_12.ves",
        r#"fn flip(x: i64) -> i64 eff [Fail[ArithOverflow]] { x / -1 }
             fn main() -> XdpAction eff [Fail[ArithOverflow]] { if flip(4) == -4 { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
    (
        "reject_13.ves",
        r#"fn five(a: u32, b: u32, c: u32, d: u32, e: u32) -> u32 { wrapping_add(a, wrapping_add(b, wrapping_add(c, wrapping_add(d, e)))) }
             fn main() -> XdpAction { if five(1, 2, 3, 4, 5) == 15 { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
    (
        "reject_14.ves",
        r#"fn has(x: Option[u32]) -> bool { match x { Some(_) => true, None => false } }
             fn main() -> XdpAction { if has(Some(1)) { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
    (
        "reject_15.ves",
        r#"fn id[T](sink x: T) -> T { x }
             fn main() -> XdpAction { if id(1) == 1 { XdpAction::Pass } else { XdpAction::Drop } }"#,
    ),
];
/// The rejected sources `vesper` must answer.
const MIN_BPF_REJECT_ANSWERS: usize = 2;
/// The out-of-subset programs `vesper` must answer.
const MIN_BPF_SUBSET_ANSWERS: usize = 18;

/// `build --target bpf` of the source at `path` (relative to the repository,
/// or absolute) answers as the reference compiler does, with the same object
/// bytes, or declines: whether it answered.
fn check_bpf_source(judge: &mut Judge, path: &str) -> bool {
    check_target_source(judge, path, "bpf")
}

/// Whether the reference compiler's answer is its wasm backend's refusal of an
/// IR operation it does not lower.
fn refused_by_rust_wasm_backend(row: &goldens::Row) -> bool {
    row.code == 1
        && matches!(&row.stderr, goldens::Stream::Inline(stderr)
            if std::str::from_utf8(stderr)
                .is_ok_and(|stderr| stderr.contains(RUST_WASM_UNSUPPORTED_OPERATION)))
}

/// `build --target <target>` of the source at `path` answers as the reference
/// compiler does, with the same output bytes, or declines: whether it
/// answered.
fn check_target_source(judge: &mut Judge, path: &str, target: &str) -> bool {
    let (repo, dir) = (judge.repo, judge.dir);
    let object = dir.join(format!("{target}.out"));
    let args = vec![
        String::from("build"),
        String::from(path),
        String::from("--target"),
        String::from(target),
        String::from("-o"),
        object.to_string_lossy().into_owned(),
    ];
    let _ = std::fs::remove_file(&object);
    // The Vesper wasm backend reclaims region memory and lowers runtime
    // sequence operations differently from the Rust backend that recorded the
    // component: those sources are compared by answer, not by bytes.
    let by_bytes = !(target == WASM_TARGET && WASM_RUN_EQUAL_SOURCES.contains(&path));
    // The Vesper wasm backend lowers an operation the Rust backend refused
    // (a gap of the reference backend, not a difference of `vesper`).
    let waive = |ours: &Answer, row: &goldens::Row| {
        target == WASM_TARGET && ours.code == 0 && refused_by_rust_wasm_backend(row)
    };
    let settle = Settle {
        outputs: if by_bytes {
            vec![object.clone()]
        } else {
            Vec::new()
        },
        waive: Some(&waive),
        ..Settle::default()
    };
    let answered = judge
        .run(
            &format!("{FAMILY_BUILD_PREFIX}{target}"),
            &args,
            repo,
            &settle,
        )
        .is_some();
    let _ = std::fs::remove_file(&object);
    answered
}

/// `source` with the `inout`/`sink` marker of each plain call argument
/// removed: a name or field path after the keyword, then `,` or `)` (a
/// parameter's `:` keeps its qualifier).
fn without_markers(source: &str) -> String {
    let bytes = source.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = String::new();
    let mut at = 0;
    while at < bytes.len() {
        let keyword = ["inout ", "sink "]
            .into_iter()
            .find(|k| source[at..].starts_with(k) && (at == 0 || !word(bytes[at - 1])));
        if let Some(keyword) = keyword {
            let mut end = at + keyword.len();
            while end < bytes.len() && (word(bytes[end]) || bytes[end] == b'.') {
                end += 1;
            }
            if end > at + keyword.len() && matches!(bytes.get(end), Some(b',' | b')')) {
                at += keyword.len();
                continue;
            }
        }
        let ch = source[at..].chars().next().unwrap();
        out.push(ch);
        at += ch.len_utf8();
    }
    out
}

/// Whether `answer` is the hand-off of a declined `migrate`: `vesper`
/// runs `vesper-migrate` for what it does not migrate yet, which the
/// local harness cannot find.
fn is_migrate_hand_off(answer: &Answer) -> bool {
    String::from_utf8_lossy(&answer.stderr).contains("is provided by the `vesper-migrate` tool")
}

/// Whether `answer` is the Wasmtime host's refusal to replace a file: it
/// cannot read a source's permissions, so a native build replaces the file
/// (the migrated text itself is compared through the printing cases).
fn is_unwritable_host(answer: &Answer) -> bool {
    String::from_utf8_lossy(&answer.stderr)
        .contains("cannot preserve source permissions on this host")
}

/// What `migrate --call-modes` did with the files so far.
#[derive(Default)]
struct CallModeTally {
    rewrites: usize,
    handed_off: usize,
}

impl CallModeTally {
    /// Runs `migrate --call-modes` on `name` (below the scratch directory)
    /// holding `source`, printing or with `--write` (the rewritten file joins
    /// the row), and counts how it went. The file is left as it was found for
    /// the next run.
    fn case(&mut self, judge: &mut Judge, name: &str, source: &str, write: bool) {
        let dir = judge.dir;
        let mut args = vec![
            String::from("migrate"),
            String::from("--call-modes"),
            name.to_owned(),
        ];
        if write {
            args.push(String::from("--write"));
        }
        let file = dir.join(name);
        std::fs::write(&file, source).unwrap();
        let hand_off = |a: &Answer| is_migrate_hand_off(a) || (write && is_unwritable_host(a));
        let settle = Settle {
            outputs: if write {
                vec![file.clone()]
            } else {
                Vec::new()
            },
            declined: Some(&hand_off),
            ..Settle::default()
        };
        let answer = judge.run(FAMILY_CALL_MODES, &args, dir, &settle);
        let written = std::fs::read(&file).unwrap();
        std::fs::write(&file, source).unwrap();
        let Some(answer) = answer else {
            self.handed_off += 1;
            return;
        };
        let changed = if write {
            written != source.as_bytes()
        } else {
            answer.stdout != source.as_bytes()
        };
        self.rewrites += usize::from(answer.code == 0 && changed);
    }
}

/// The `.ves` files below `dir`, relative to it, in path order.
fn ves_files_below(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fixture_entries(&next) {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|x| x == "ves") {
                let rel = path.strip_prefix(dir).unwrap_or(&path);
                found.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found.sort();
    found
}

/// Copies the package directory `from` (files only, no `target`) to `to`.
fn copy_package(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in fixture_entries(from) {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            if entry.file_name() != "target" {
                copy_package(&path, &target);
            }
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// `migrate --call-modes FILE` (printing, and with `--write`) of each
/// [`CALL_MODE_SOURCES`] source, of each corpus file with its markers
/// removed, and of the source modules of copies of the package fixtures
/// with theirs removed answers as the reference compiler does, with the same
/// rewritten file, or hands the file off.
fn check_call_modes(judge: &mut Judge) {
    let (repo, dir) = (judge.repo, judge.dir);
    let calls = dir.join("calls");
    std::fs::create_dir_all(&calls).unwrap();
    // Each source and the name its file gets: the built-in sources by
    // position, the corpus files by path, so a new corpus file shifts nothing.
    let mut sources: Vec<(String, String)> = CALL_MODE_SOURCES
        .iter()
        .enumerate()
        .map(|(i, s)| (format!("builtin{i}"), s.to_string()))
        .collect();
    for rel in corpus(repo) {
        let text = std::fs::read_to_string(repo.join(&rel)).unwrap_or_default();
        let stripped = without_markers(&text);
        if stripped != text {
            sources.push((rel.replace(['/', '.'], "_"), stripped));
        }
    }
    let mut tally = CallModeTally::default();
    for (stem, source) in &sources {
        for write in [false, true] {
            let name = format!("calls/{stem}{}.ves", if write { "_w" } else { "" });
            tally.case(judge, &name, source, write);
        }
    }
    let standalone = tally.rewrites;
    for package in package_dirs(repo) {
        let copy = dir.join(format!("call-package-{}", package.replace('/', "_")));
        copy_package(&repo.join(&package), &copy);
        for rel in ves_files_below(&copy) {
            let text = std::fs::read_to_string(copy.join(&rel)).unwrap_or_default();
            let stripped = without_markers(&text);
            if stripped == text {
                continue;
            }
            let name = format!("call-package-{}/{rel}", package.replace('/', "_"));
            for write in [false, true] {
                tally.case(judge, &name, &stripped, write);
            }
        }
    }
    let handmade = dir.join("call-handmade");
    std::fs::create_dir_all(handmade.join("src")).unwrap();
    std::fs::write(handmade.join("Loom.toml"), CALL_MODE_PACKAGE_MANIFEST).unwrap();
    for (rel, text) in CALL_MODE_PACKAGE_MODULES {
        std::fs::write(handmade.join(rel), text).unwrap();
    }
    for (rel, text) in CALL_MODE_PACKAGE_MODULES {
        for write in [false, true] {
            tally.case(judge, &format!("call-handmade/{rel}"), text, write);
        }
    }
    for (i, (manifest, modules)) in CALL_MODE_BROKEN_PACKAGES.iter().enumerate() {
        let broken = dir.join(format!("call-broken-{i}"));
        std::fs::create_dir_all(broken.join("src")).unwrap();
        std::fs::write(broken.join("Loom.toml"), manifest).unwrap();
        for (rel, text) in *modules {
            std::fs::write(broken.join(rel), text).unwrap();
        }
        for (rel, text) in *modules {
            for write in [false, true] {
                tally.case(judge, &format!("call-broken-{i}/{rel}"), text, write);
            }
        }
    }
    let in_packages = tally.rewrites - standalone;
    eprintln!(
        "migrate --call-modes: {} rewrites ({in_packages} in packages), {} handed off",
        tally.rewrites, tally.handed_off
    );
    judge.assert_family("call-modes", FAMILY_CALL_MODES, 0);
    if judge.checking() {
        assert!(
            standalone >= MIN_CALL_MODE_REWRITES,
            "only {standalone} call-mode cases rewrote a source"
        );
        assert!(
            in_packages >= MIN_CALL_MODE_PACKAGE_REWRITES,
            "only {in_packages} call-mode cases rewrote a package module"
        );
    }
}

/// `build --target bpf` of each eBPF fixture, and of the rejected sources,
/// answers as the reference compiler does, or declines.
fn check_bpf_programs(judge: &mut Judge) {
    let (repo, dir) = (judge.repo, judge.dir);
    let mut answered = 0;
    for rel in fixture_sources(repo, BPF_FIXTURES) {
        if check_bpf_source(judge, &rel) {
            answered += 1;
        }
    }
    let written = |name: &str, text: String| -> String {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap_or_else(|err| panic!("write {}: {err}", path.display()));
        path.to_string_lossy().into_owned()
    };
    let mut rejected = 0;
    for (name, source) in BPF_REJECTS {
        if check_bpf_source(judge, &written(name, source.to_string())) {
            rejected += 1;
        }
    }
    let mut accepted = 0;
    for (name, body) in BPF_ACCEPTED {
        if check_bpf_source(judge, &written(name, format!("{BPF_PRELUDE}{body}"))) {
            accepted += 1;
        }
    }
    let mut refused = 0;
    for (name, body) in BPF_OUT_OF_SUBSET {
        if check_bpf_source(judge, &written(name, format!("{BPF_PRELUDE}{body}"))) {
            refused += 1;
        }
    }
    judge.assert_family("eBPF", &format!("{FAMILY_BUILD_PREFIX}bpf"), 0);
    if judge.checking() {
        assert!(
            answered >= MIN_BPF_ANSWERS,
            "only {answered} eBPF builds answered"
        );
        assert!(
            rejected >= MIN_BPF_REJECT_ANSWERS,
            "only {rejected} rejected eBPF sources answered"
        );
        assert!(
            accepted >= MIN_BPF_ACCEPTED_ANSWERS,
            "only {accepted} accepted eBPF sources built"
        );
        assert!(
            refused >= MIN_BPF_SUBSET_ANSWERS,
            "only {refused} out-of-subset eBPF sources answered"
        );
    }
}

fn assert_emitted_ir(judge: &mut Judge, input: &Path, flags: &[&str]) -> Answer {
    let mut args = vec![
        String::from("emit"),
        input.to_string_lossy().into_owned(),
        String::from("--emit"),
        String::from("ir"),
    ];
    args.extend(flags.iter().map(|flag| String::from(*flag)));
    let dir = judge.dir;
    let answer = judge
        .run(FAMILY_REWRITTEN_IR, &args, dir, &Settle::default())
        .unwrap_or_else(|| panic!("the rewritten IR case {args:?} was declined"));
    assert_eq!(answer.code, 0, "{}", show(&answer));
    answer
}

/// Declines print only the CLI's refusal. Source diagnostics can contain the
/// same words in a displayed source line or path.
fn is_decline(answer: &Answer, args: &[String]) -> bool {
    if answer.code != 1 || !answer.stdout.is_empty() {
        return false;
    }
    let Some(message) = std::str::from_utf8(&answer.stderr)
        .ok()
        .and_then(|stderr| stderr.strip_prefix("vesper: "))
        .and_then(|stderr| stderr.strip_suffix('\n'))
    else {
        return false;
    };
    matches!(
        message,
        PASS_NOT_YET | BACKEND_NOT_YET | "Forge frontend could not establish a checked result"
    ) || args.first().is_some_and(|command| {
        message.strip_suffix(COMMAND_NOT_YET) == Some(command.as_str())
            || message
                .strip_prefix("`vesper ")
                .and_then(|rest| rest.strip_suffix(ENGINE_REFUSED))
                == Some(command.as_str())
    })
}

/// `build --target wasm32-wasip2` of the wasm backend's fixtures and of every
/// `WASM_CORPUS_STRIDE`th corpus source answers as the reference compiler does,
/// with the same component bytes, or declines.
fn check_wasm_programs(judge: &mut Judge) {
    let repo = judge.repo;
    let mut paths = fixture_sources(repo, WASM_FIXTURES);
    paths.extend(corpus(repo).into_iter().step_by(WASM_CORPUS_STRIDE));
    // The fixtures are also corpus sources: each case is recorded once.
    let mut seen = std::collections::BTreeSet::new();
    paths.retain(|path| seen.insert(path.clone()));
    let mut answered = 0;
    if let Some(cli) = judge.cli {
        let dir = judge.dir;
        let canonical_object = dir.join(format!("{WASM_TARGET}.out"));
        let canonical_str = canonical_object.to_string_lossy().into_owned();
        let workers = gate_worker_count(WASM_BUILD_CASE_MIB);
        let results = run_parallel(&paths, workers, |index, rel| {
            let object = dir.join(format!("{WASM_TARGET}-{index}.out"));
            let object_str = object.to_string_lossy().into_owned();
            let args = vec![
                String::from("build"),
                rel.clone(),
                String::from("--target"),
                String::from(WASM_TARGET),
                String::from("-o"),
                object_str.clone(),
            ];
            let _ = std::fs::remove_file(&object);
            let mut argv = vec!["vesper".to_string()];
            argv.extend(args.iter().cloned());
            let answer = cli
                .prepared
                .answer(&argv, repo)
                .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
            let by_bytes = !WASM_RUN_EQUAL_SOURCES.contains(&rel.as_str());
            let outputs = if by_bytes {
                Some(vec![
                    std::fs::read(&object).unwrap_or_else(|_| OUTPUT_MISSING.to_vec()),
                ])
            } else {
                None
            };
            let _ = std::fs::remove_file(&object);
            (args, object_str, answer, outputs)
        });
        let family = format!("{FAMILY_BUILD_PREFIX}{WASM_TARGET}");
        for (rel, (args, object_str, answer, outputs)) in paths.iter().zip(results) {
            let key = format!("build {rel} --target {WASM_TARGET} -o {canonical_str}");
            let waive = |ours: &Answer, row: &goldens::Row| {
                ours.code == 0 && refused_by_rust_wasm_backend(row)
            };
            let settle = Settle {
                key: Some(key),
                tokens: vec![(object_str, "$DIR/wasm32-wasip2.out")],
                waive: Some(&waive),
                ..Settle::default()
            };
            if judge
                .settle_answer_with_outputs(&family, &args, answer, &settle, outputs)
                .is_some()
            {
                answered += 1;
            }
        }
    } else {
        for rel in &paths {
            if check_target_source(judge, rel, WASM_TARGET) {
                answered += 1;
            }
        }
    }
    eprintln!("wasm builds answered: {answered} of {}", paths.len());
    judge.assert_family(
        "wasm build",
        &format!("{FAMILY_BUILD_PREFIX}{WASM_TARGET}"),
        paths.len(),
    );
}

/// `build --codegen verified` of each verified-codegen fixture, and of the
/// refused flag combinations, answers as the reference compiler does with the
/// same executable bytes, or declines.
fn check_verified_programs(judge: &mut Judge) {
    let (repo, dir) = (judge.repo, judge.dir);
    let target = dir.join("verified.out");
    let mut cases: Vec<Vec<String>> = fixture_sources(repo, VERIFIED_FIXTURES)
        .into_iter()
        .map(|rel| {
            vec![
                String::from("build"),
                rel,
                String::from("--codegen"),
                String::from("verified"),
                String::from("--target"),
                String::from(LIB_TARGET),
                String::from("-o"),
                target.to_string_lossy().into_owned(),
            ]
        })
        .collect();
    let first = cases[0][1].clone();
    for flags in VERIFIED_FLAG_CASES {
        let mut args = vec![String::from("build"), first.clone()];
        args.extend(flags.iter().map(|flag| flag.to_string()));
        cases.push(args);
    }
    for args in cases {
        let _ = std::fs::remove_file(&target);
        let settle = Settle {
            outputs: vec![target.clone()],
            ..Settle::default()
        };
        judge.run(FAMILY_VERIFIED, &args, repo, &settle);
        let _ = std::fs::remove_file(&target);
    }
    eprintln!(
        "verified builds answered: {}",
        judge.answered(FAMILY_VERIFIED)
    );
    judge.assert_family(
        "verified build",
        FAMILY_VERIFIED,
        MIN_VERIFIED_ANSWERS + VERIFIED_FLAG_CASES.len(),
    );
}

/// With `VESPER_VERIFIED_PROTOCOL=words` the verified executable writes its
/// result's eight little-endian bytes to standard output; without it the
/// result is the exit status (its low byte) and nothing is written.
fn check_verified_words(judge: &mut Judge) {
    let Some(cli) = judge.cli else {
        return;
    };
    let dir = judge.dir;
    let source = dir.join("words.ves");
    let target = dir.join("words.out");
    std::fs::write(&source, WORDS_PROGRAM).unwrap();
    let args: Vec<String> = [
        "vesper",
        "build",
        "words.ves",
        "--codegen",
        "verified",
        "--target",
        LIB_TARGET,
        "-o",
        "words.out",
    ]
    .iter()
    .map(|word| word.to_string())
    .collect();
    for (env, expect_stdout) in [
        (Vec::new(), Vec::new()),
        (
            vec![(VERIFIED_PROTOCOL_VARIABLE, VERIFIED_PROTOCOL_WORDS)],
            WORDS_RESULT.to_le_bytes().to_vec(),
        ),
    ] {
        let _ = std::fs::remove_file(&target);
        let built = cli
            .prepared
            .answer_with_env(&args, dir, &env)
            .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
        assert_eq!(built.code, 0, "words build: {}", show(&built));
        // The executable is for LIB_TARGET; only that host can run it.
        if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            continue;
        }
        // `chmod` is unsupported under WASI, so the build leaves it unmarked.
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(EXECUTABLE_MODE))
            .expect("mark the executable");
        let run = Command::new(&target).output().expect("run the executable");
        assert_eq!(run.stdout, expect_stdout, "stdout with env {env:?}");
        if env.is_empty() {
            assert_eq!(
                run.status.code(),
                Some((WORDS_RESULT & EXIT_STATUS_MASK) as i32),
                "exit status without the switch"
            );
        } else {
            assert_eq!(run.status.code(), Some(0), "exit status with words");
        }
    }
}

#[test]
fn distinguishes_refusals_from_source_diagnostics() {
    let answer = |stderr: &str| Answer {
        code: 1,
        stdout: Vec::new(),
        stderr: stderr.as_bytes().to_vec(),
    };
    let check = [String::from("check")];
    let lint = [String::from("lint")];
    assert!(is_decline(
        &answer("vesper: not yet in the Rust-free vesper (#2922)\n"),
        &check
    ));
    assert!(is_decline(
        &answer("vesper: this command's backend is not yet in the Rust-free vesper (#2922)\n"),
        &check
    ));
    assert!(is_decline(
        &answer("vesper: lint: not yet in the Rust-free vesper (#2831)\n"),
        &lint
    ));
    assert!(is_decline(
        &answer(
            "vesper: `vesper lint` is not available in the Rust-free vesper yet: its engine is still the Rust compiler's (#1996)\n"
        ),
        &lint
    ));
    assert!(!is_decline(
        &answer(
            "[E0002] Error: expected identifier\n 1 │ fn broken( { // this operation is not available in legacy mode\nvesper: 1 syntax error(s)\n"
        ),
        &check
    ));
    assert!(!is_decline(
        &answer("vesper: not yet in the Rust-free vesper (#2922).ves: No such file or directory\n"),
        &check
    ));
}

/// The `vesper tool-facts` cases that need no corpus source: each is the
/// arguments after `tool-facts`, with `{out}` the facts file's path and
/// `{dir}` the directory of the fixtures written by [`tool_facts_fixtures`].
const TOOL_FACTS_CASES: &[&[&str]] = &[
    &[],
    &["publish"],
    &["publish", "--out", "{out}"],
    &["publish", "--out", "{out}", "--source", "{dir}/ok.ves"],
    &[
        "publish",
        "--out",
        "{out}",
        "--source",
        "{dir}/missing.ves",
        "--package",
        "@demo/x",
    ],
    &[
        "publish",
        "--out",
        "{out}",
        "--source",
        "{dir}/ok.ves",
        "--package",
        "@demo/x",
    ],
    &[
        "publish",
        "--out",
        "{out}",
        "--source",
        "{dir}/ok.ves",
        "--package",
        "notapackage",
    ],
    &[
        "publish",
        "--source",
        "{dir}/ok.ves",
        "--package",
        "@demo/x",
        "--out",
        "{out}",
    ],
    &[
        "publish",
        "--out",
        "{out}",
        "--source",
        "{dir}/broken.ves",
        "--package",
        "@demo/x",
    ],
    &[
        "publish",
        "--out",
        "{out}",
        "--source",
        "{dir}/unchecked.ves",
        "--package",
        "@demo/x",
    ],
    &[
        "publish",
        "--out",
        "{dir}/no-such-dir/facts.json",
        "--source",
        "{dir}/ok.ves",
        "--package",
        "@demo/x",
    ],
    &[
        "publish",
        "--out",
        "{out}",
        "--source",
        "{dir}/not-utf8.ves",
        "--package",
        "@demo/x",
    ],
    &["chroma", "--out", "{out}", "--source", "{dir}/broken.ves"],
    &[
        "chroma",
        "--out",
        "{out}",
        "--source",
        "{dir}/unchecked.ves",
    ],
    &["chroma", "--out", "{out}", "--source", "{dir}/ok.ves"],
    &["chroma", "--out", "{out}"],
    &["chroma", "--source", "{dir}/ok.ves"],
    &["shot", "--out", "{out}", "--source", "{dir}/broken.ves"],
    &[
        "shot",
        "--out",
        "{out}",
        "--source",
        "{dir}/broken.ves",
        "--span",
        "0..40",
        "--span",
        "3..4",
    ],
    &[
        "shot",
        "--out",
        "{out}",
        "--source",
        "{dir}/unchecked.ves",
        "--span",
        "16..17",
        "--span",
        "0..40",
        "--span",
        "17..18",
        "--span",
        "0..1",
    ],
    &[
        "shot",
        "--out",
        "{out}",
        "--source",
        "{dir}/ok.ves",
        "--span",
        "0..1",
    ],
    &[
        "shot",
        "--out",
        "{out}",
        "--source",
        "{dir}/unchecked.ves",
        "--doctest",
        "{dir}/ok.ves",
    ],
    &["shot", "--span", "1..", "--out", "{out}"],
    &["bogus", "--out", "{out}", "--source", "{dir}/ok.ves"],
    &["bogus", "--out", "{out}", "--source", "{dir}/missing.ves"],
    &["publish", "--bogus"],
    &["publish", "--out"],
    &["publish", "--source"],
    &["publish", "--package"],
    &["publish", "--fuel", "abc"],
    &["publish", "--fuel", ""],
    &["publish", "--fuel", "+"],
    &["publish", "--fuel", "-1"],
    &["publish", "--fuel", "18446744073709551616"],
    &["publish", "--steps", "18446744073709551615"],
    &["publish", "--steps", "+7"],
    &["publish", "--span", "5"],
    &["publish", "--span", "a..b"],
    &["publish", "--span", "1..2..3"],
    &["publish", "--span", "..2"],
    &["publish", "--span", "+1..+2"],
    &["publish", "--asm", "--out"],
    &["publish", "--out", "{out}", "extra"],
    &["--out", "{out}"],
];
/// (Reading a directory as the source is left out: WASI reports `EBADF` where
/// A callout span that covers a whole source of the corpus.
const SHOT_WHOLE_SPAN: usize = 1 << 20;
/// The packages `publish` names its interface under.
const TOOL_FACTS_PACKAGES: &[&str] = &["@demo/corpus", "std/demo"];
/// At least this many `tool-facts` cases must answer (not decline).
const MIN_TOOL_FACTS_ANSWERS: usize = 1000;

/// The fixtures [`TOOL_FACTS_CASES`] name, in `dir`.
fn tool_facts_fixtures(dir: &Path) {
    std::fs::write(
        dir.join("ok.ves"),
        "effect Tick { fn tick() -> u64; }\npub fn run() -> u64 eff [Tick] { Tick::tick() }\npub fn id(x: u64) -> u64 { x }\n",
    )
    .unwrap();
    std::fs::write(dir.join("broken.ves"), SYNTAX_ERROR).unwrap();
    std::fs::write(dir.join("unchecked.ves"), "fn f() -> u64 { x }\n").unwrap();
    std::fs::write(dir.join("not-utf8.ves"), [0xff, 0xfe, b'\n']).unwrap();
}

/// The bindings of the doubling sources: a few under the type budget of the
/// editor profile (2048 nodes), some between it and the hard maximum (32768)
/// and some far above.
/// The `kind` of a budget fallback in a facts document.
/// The end of a recorded `shot` key: the placeholder of its output file.
const SHOT_OUT_SUFFIX: &str = " --out {out}";
const GROWTH_REFUSAL_KIND: &str = "\"budget\"";
const GROWTH_BINDINGS: &[usize] = &[3, 9, 10, 11, 12, 14, 15, 16, 25];

/// Sources of the tuple growth envelope (`tuple_growth.rs`): each name and
/// text. Those the reference compiler refuses with a `budget` fallback must be
/// answered by `chroma`, not declined.
fn growth_fixtures() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for &n in GROWTH_BINDINGS {
        let mut join = "fn f(c: bool) -> bool { let a = 0;".to_owned();
        let mut pair = "copy struct P[A, B] { l: A, r: B } fn f() -> u64 { let a = 0;".to_owned();
        let mut chain = "fn f() -> u64 { let a = 0;".to_owned();
        let mut tuple = "fn f() -> u64 { let a = (0, 0);".to_owned();
        for _ in 0..n {
            join.push_str("let a = if c { Ok(a) } else { Err(a) };");
            pair.push_str("let a = P { l: a, r: a };");
            chain.push_str("let a = Some(a);");
            tuple.push_str("let a = (a, a);");
        }
        join.push_str("c }");
        pair.push_str("0 }");
        chain.push_str("0 }");
        tuple.push_str("0 }");
        out.push((format!("grow-join-{n}"), join));
        out.push((format!("grow-pair-{n}"), pair));
        out.push((format!("grow-chain-{n}"), chain));
        out.push((format!("grow-tuple-{n}"), tuple));
    }
    let mut nested = "copy struct P[A, B] { l: A, r: B } copy struct D[T] { x: P[T, T] }
        fn f() -> u64 { let v: Option["
        .to_owned();
    for _ in 0..12 {
        nested.push_str("D[");
    }
    nested.push_str("u64");
    nested.push_str(&"]".repeat(12));
    nested.push_str("] = None; 0 }");
    out.push(("grow-nested".into(), nested));
    for (name, source) in [
        (
            "grow-admitted",
            "fn f(x: u64) -> Option[u64] { if x > 1 { Some(x) } else { None } }
             fn g(r: Result[u64, u32]) -> u64 { match r { Ok(n) => n, Err(_) => 0 } }
             fn h() -> Result[u64, u32] { Result::Ok[u64, u32](4) }",
        ),
        (
            "grow-struct",
            "copy struct Pair[A, B] { left: A, right: B }
             fn f(x: u64) -> u64 { let p = Pair { left: x, right: Some(x) }; p.left }",
        ),
        (
            "grow-handler",
            "copy enum E { Bad(u64) }
             fn g(x: u64) -> Result[u64, E] { if x > 9 { Err(Bad(x)) } else { Ok(x) } }
             fn f(x: u64) -> Result[u64, E] eff [Fail[E]] { let y = g(x)?; Ok(y) }
             fn h(x: u64) -> Result[u64, E] {
                 handle Fail[E] in { f(x) } with {
                     return value => value,
                     raise(error, resume) => Err(error),
                 }
             }",
        ),
        (
            "grow-resume",
            "copy enum E { Bad(u64) }
             fn f(x: u64) -> Result[u64, E] eff [Fail[E]] { Ok(x) }
             fn h(x: u64) -> Result[u64, E] {
                 handle Fail[E] in { f(x) } with {
                     return value => value,
                     raise(error, resume) => { let k = resume; Err(error) },
                 }
             }",
        ),
        (
            "grow-shadow",
            "copy enum Option[T] { Some(T), None } fn f() -> Option[u64] { Some(1) }",
        ),
        (
            "grow-spelled",
            "copy enum M { Some(u64) } fn f() -> M { Some(1) }",
        ),
        (
            "grow-unused",
            "linear struct Callback[T] { f: fn() -> T }
             fn main() -> i64 { let p = (1, 2); let (a, b) = p; a }",
        ),
        (
            "grow-unbounded",
            "linear struct Callback[T] { f: fn() -> T }
             linear struct Holder[T] { c: Callback[T] }
             fn main() -> i64 { let p = (1, 2); let (a, b) = p; a }
             fn g(h: Holder[i64]) -> i64 { 0 }",
        ),
        (
            "grow-nullary",
            "copy enum E[T] { A, B(fn() -> T) }
             fn main() -> i64 { let e: E[i64] = A; let p = (1, 2); let (a, b) = p; a }",
        ),
        (
            "grow-closure",
            "fn f() -> u64 { let t = (1, 2); let g = |x: u64| x; 0 }",
        ),
        (
            "grow-loop",
            "fn f() -> u64 { let t = (1, 2); let mut i = 0; while i < 3 { i += 1; } 0 }",
        ),
        (
            "grow-index",
            "fn f(xs: Slice[u64]) -> u64 { let t = (1, 2); xs[0] }",
        ),
        (
            "grow-trait",
            "trait Show { fn show(in self) -> u64; } fn f() -> u64 { let t = (1, 2); 0 }",
        ),
        (
            "grow-generic-fn",
            "fn id[T](x: T) -> T { x } fn f() -> u64 { let t = (1, 2); id(3) }",
        ),
    ] {
        out.push((name.into(), source.into()));
    }
    out
}

/// The span of the fallback in a `chroma` facts document: the `start` and
/// `end` of its `"span":{"end":E,"start":S}`.
fn fallback_span(json: &str) -> Option<(usize, usize)> {
    let rest = json.split("\"span\":{\"end\":").nth(1)?;
    let (end, rest) = rest.split_once(",\"start\":")?;
    let start: String = rest.chars().take_while(char::is_ascii_digit).collect();
    Some((start.parse().ok()?, end.parse().ok()?))
}

/// `vesper tool-facts` answers as the reference compiler: the exit status,
/// both streams and the facts file, over the argument cases and `publish`
/// of every corpus source (and its syntax-error twin).
fn check_tool_facts(judge: &mut Judge) {
    let (repo, dir) = (judge.repo, judge.dir);
    let fixtures = dir.join("tool-facts");
    std::fs::create_dir_all(&fixtures).unwrap();
    tool_facts_fixtures(&fixtures);
    let fixtures_text = fixtures.to_string_lossy().into_owned();
    let out = dir.join("facts.json");
    let mut cases: Vec<Vec<String>> = TOOL_FACTS_CASES
        .iter()
        .map(|case| {
            std::iter::once("tool-facts")
                .chain(case.iter().copied())
                .map(String::from)
                .collect()
        })
        .collect();
    let sources = corpus(repo);
    let mut inputs: Vec<(String, PathBuf)> = Vec::new();
    for rel in &sources {
        inputs.push((rel.clone(), repo.join(rel)));
        let mut text = std::fs::read(repo.join(rel)).unwrap();
        text.extend_from_slice(SYNTAX_ERROR.as_bytes());
        let twin = dir.join(TOOL_FACTS_BROKEN_DIR).join(rel);
        std::fs::create_dir_all(twin.parent().unwrap()).unwrap();
        std::fs::write(&twin, text).unwrap();
        inputs.push((format!("{TOOL_FACTS_BROKEN_DIR}/{rel}"), twin));
    }
    for (label, path) in &inputs {
        // Each source publishes under a package chosen by its name, so a new
        // source moves no other case.
        let at = label.bytes().map(usize::from).sum::<usize>() % TOOL_FACTS_PACKAGES.len();
        cases.push(
            [
                "tool-facts",
                "publish",
                "--source",
                &path.to_string_lossy(),
                "--package",
                TOOL_FACTS_PACKAGES[at],
                "--out",
                "{out}",
            ]
            .iter()
            .map(|a| a.to_string())
            .collect(),
        );
    }
    // `lint`: the facts of each source (and of its syntax-error twin) from a
    // list of one path. A source `vesper` does not answer hands
    // the whole command back, which the judge counts as a decline.
    let lists = fixtures.join(TOOL_FACTS_LISTS_DIR);
    std::fs::create_dir_all(&lists).unwrap();
    for (label, path) in &inputs {
        let list = lists.join(format!("{}.txt", label.replace('/', "__")));
        std::fs::write(&list, format!("{}\n", path.display())).unwrap();
        cases.push(
            [
                "tool-facts",
                "lint",
                "--source",
                &list.to_string_lossy(),
                "--out",
                "{out}",
            ]
            .iter()
            .map(|a| a.to_string())
            .collect(),
        );
    }
    // The growth fixtures run through `chroma` and `shot` only: `publish` has
    // no guard, and checking a doubled type is the checker's own budget.
    let growth_dir = fixtures.join("growth");
    std::fs::create_dir_all(&growth_dir).unwrap();
    for (name, source) in growth_fixtures() {
        let path = growth_dir.join(format!("{name}.ves"));
        std::fs::write(&path, source).unwrap();
        inputs.push((name, path));
    }
    // The `chroma` cases the Rust compiler answers with a `budget` fallback
    // for a growth fixture: declining them would hide a refusal `vesper`
    // misses. Recorded as the rows of their own family.
    let mut refusals: std::collections::BTreeSet<String> = if judge.checking() {
        judge
            .families
            .of(FAMILY_TOOL_FACTS_REFUSALS)
            .keys()
            .map(String::from)
            .collect()
    } else {
        Default::default()
    };
    let mut found_refusals: std::collections::BTreeSet<String> = Default::default();
    for (label, path) in &inputs {
        let path = path.to_string_lossy().into_owned();
        let chroma = |kind: &str, spans: &[(usize, usize)]| -> Vec<String> {
            let mut args = vec![
                "tool-facts".to_string(),
                kind.to_string(),
                "--source".to_string(),
                path.clone(),
            ];
            for (start, end) in spans {
                args.push("--span".to_string());
                args.push(format!("{start}..{end}"));
            }
            args.extend(["--out".to_string(), "{out}".to_string()]);
            args
        };
        cases.push(chroma("chroma", &[]));
        // The callout spans: the fallback's own span (from the reference's
        // `chroma` when recording; the recorded cases say it when checking, so
        // a `chroma` that this side answers differently moves no other case)
        // and its first byte, then fixed windows.
        let mut spans = vec![(0, 1), (8, 16), (0, SHOT_WHOLE_SPAN)];
        if judge.checking() {
            let base = judge.template_key(&chroma("shot", &spans));
            let base = base
                .strip_suffix(SHOT_OUT_SUFFIX)
                .unwrap_or(&base)
                .to_string();
            let recorded: Vec<String> = judge
                .families
                .of(FAMILY_TOOL_FACTS)
                .keys()
                .filter_map(|k| k.strip_prefix(&base).map(String::from))
                .collect();
            for rest in recorded {
                let Some(extra) = rest.strip_suffix(SHOT_OUT_SUFFIX) else {
                    continue;
                };
                spans.extend(
                    extra
                        .split(" --span ")
                        .filter(|t| !t.is_empty())
                        .filter_map(|t| {
                            let (start, end) = t.split_once("..")?;
                            Some((start.parse().ok()?, end.parse().ok()?))
                        }),
                );
            }
        } else {
            let probe = dir.join("probe.json");
            let _ = std::fs::remove_file(&probe);
            let probe_args = [
                "tool-facts",
                "chroma",
                "--source",
                path.as_str(),
                "--out",
                &probe.to_string_lossy(),
            ]
            .map(String::from);
            judge.probe(&probe_args, dir);
            let facts = std::fs::read_to_string(&probe).ok();
            if label.starts_with("grow-")
                && facts
                    .as_ref()
                    .is_some_and(|json| json.contains(GROWTH_REFUSAL_KIND))
            {
                found_refusals.insert(judge.template_key(&chroma("chroma", &[])));
            }
            if let Some((start, end)) = facts.as_deref().and_then(fallback_span) {
                spans.extend([
                    (start, end),
                    (start, start + 1),
                    (start.saturating_sub(1), end),
                ]);
            }
        }
        cases.push(chroma("shot", &spans));
    }
    let mut declined_refusals = Vec::new();
    if let Some(cli) = judge.cli {
        let workers = gate_worker_count(TOOL_FACTS_CASE_MIB);
        let prepared_cases: Vec<(Vec<String>, Vec<String>, PathBuf, String)> = cases
            .into_iter()
            .enumerate()
            .map(|(index, template)| {
                let case_out = dir.join(format!("facts-{index}.json"));
                let case_out_str = case_out.to_string_lossy().into_owned();
                let args: Vec<String> = template
                    .iter()
                    .map(|a| {
                        a.replace("{out}", &case_out_str)
                            .replace("{dir}", &fixtures_text)
                    })
                    .collect();
                (template, args, case_out, case_out_str)
            })
            .collect();
        let results = run_parallel(&prepared_cases, workers, |_, (_, args, case_out, _)| {
            let _ = std::fs::remove_file(case_out);
            let mut argv = vec!["vesper".to_string()];
            argv.extend(args.iter().cloned());
            let answer = cli
                .prepared
                .answer(&argv, dir)
                .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
            let bytes = std::fs::read(case_out).unwrap_or_else(|_| OUTPUT_MISSING.to_vec());
            let _ = std::fs::remove_file(case_out);
            (answer, bytes)
        });
        for ((template, args, _, case_out_str), (answer, bytes)) in
            prepared_cases.into_iter().zip(results)
        {
            let key = judge.template_key(&template);
            let settle = Settle {
                key: Some(template.join(" ")),
                tokens: vec![(case_out_str, "{out}")],
                ..Settle::default()
            };
            if judge
                .settle_answer_with_outputs(
                    FAMILY_TOOL_FACTS,
                    &args,
                    answer,
                    &settle,
                    Some(vec![bytes]),
                )
                .is_none()
                && refusals.contains(&key)
            {
                declined_refusals.push(key);
            }
        }
    } else {
        for template in cases {
            let _ = std::fs::remove_file(&out);
            let fill = |a: &String| {
                a.replace("{out}", &out.to_string_lossy())
                    .replace("{dir}", &fixtures_text)
            };
            let args: Vec<String> = template.iter().map(fill).collect();
            let key = judge.template_key(&template);
            let settle = Settle {
                outputs: vec![out.clone()],
                key: Some(template.join(" ")),
                tokens: vec![(out.to_string_lossy().into_owned(), "{out}")],
                ..Settle::default()
            };
            if judge.run(FAMILY_TOOL_FACTS, &args, dir, &settle).is_none()
                && refusals.contains(&key)
            {
                declined_refusals.push(key);
            }
        }
    }
    assert!(
        declined_refusals.is_empty(),
        "declined a refusal the Rust compiler answers: {declined_refusals:?}"
    );
    // The refusals are recorded once, and expected again by the repeat.
    let (checking, repeat) = (judge.checking(), judge.repeat);
    let family = judge.families.of(FAMILY_TOOL_FACTS_REFUSALS);
    let empty = Answer {
        code: 0,
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    if checking {
        for key in std::mem::take(&mut refusals) {
            family.declined(&key);
        }
    } else {
        for key in &found_refusals {
            if repeat {
                if let Some(report) = family.expect(key, &empty) {
                    judge.problems.push(format!("not repeatable: {report}"));
                }
            } else {
                family.record(key, &empty);
            }
        }
    }
    eprintln!(
        "tool-facts: {} answered, {} declined",
        judge.answered(FAMILY_TOOL_FACTS),
        judge.declined.get(FAMILY_TOOL_FACTS).copied().unwrap_or(0)
    );
    judge.assert_family("tool-facts", FAMILY_TOOL_FACTS, MIN_TOOL_FACTS_ANSWERS);
}

/// The sources `tool-facts top` runs: each name and text.
const TOP_FIXTURES: &[(&str, &str)] = &[
    ("top-ok.ves", "fn main() -> u64 {\n    7\n}\n"),
    (
        "top-two.ves",
        "fn go() -> u64 {\n    1\n}\nfn main() -> u64 {\n    2\n}\n",
    ),
    ("top-args.ves", "fn main(x: u64) -> u64 {\n    x\n}\n"),
    (
        "top-effect.ves",
        "effect Tick { fn tick() -> u64; }\nfn main() -> u64 eff [Tick] {\n    Tick::tick()\n}\n",
    ),
    (
        "top-handled.ves",
        "effect Tick { fn tick() -> u64; }\nfn main() -> u64 {\n    handle Tick in {\n        Tick::tick()\n    } with {\n        return v => v,\n        tick(resume) => resume(4),\n    }\n}\n",
    ),
    (
        "top-linear.ves",
        "linear struct Ticket {}\nfn main() -> Ticket {\n    Ticket {}\n}\n",
    ),
    ("top-loop.ves", "fn main() -> u64 {\n    main()\n}\n"),
    (
        "top-sum.ves",
        "fn main() -> u64 {\n    let mut i: u64 = 0;\n    let mut total: u64 = 0;\n    while i < 50 {\n        total = wrapping_add(total, i);\n        i = wrapping_add(i, 1);\n    }\n    total\n}\n",
    ),
];

/// Linear sources `tool-facts top` runs with the resource observer: each runs
/// `main` under `TOP_LINEAR_FUEL`.
const TOP_LINEAR_FIXTURES: &[(&str, &str)] = &[
    (
        "top-lin-one.ves",
        "linear struct Ticket {}\nfn main() -> Ticket {\n    Ticket {}\n}\n",
    ),
    (
        "top-lin-consumed.ves",
        "linear struct Ticket {}\nfn main() -> i64 {\n    let Ticket {} = Ticket {};\n    0\n}\n",
    ),
    (
        "top-lin-mixed.ves",
        "linear struct Ticket {}\nfn main() -> Ticket {\n    let a = Ticket {};\n    let Ticket {} = a;\n    Ticket {}\n}\n",
    ),
    (
        "top-lin-tuple.ves",
        "linear struct Ticket {}\nfn main() -> (Ticket, Ticket) {\n    (Ticket {}, Ticket {})\n}\n",
    ),
    (
        "top-lin-sink.ves",
        "linear struct Ticket {}\nfn eat(sink t: Ticket) -> i64 {\n    let Ticket {} = t;\n    1\n}\nfn main() -> Ticket {\n    let _ = eat(Ticket {});\n    Ticket {}\n}\n",
    ),
    (
        "top-lin-match.ves",
        "linear struct Ticket {}\nfn main() -> i64 {\n    let t = Ticket {};\n    match t {\n        Ticket {} => 5,\n    }\n}\n",
    ),
    (
        "top-lin-peek.ves",
        "linear struct Ticket {}\nfn peek(in t: Ticket) -> i64 {\n    match t {\n        Ticket {} => 1,\n    }\n}\nfn main() -> Ticket {\n    let t = Ticket {};\n    let _ = peek(t);\n    t\n}\n",
    ),
    (
        "top-lin-two.ves",
        "linear struct Ticket {}\nlinear struct Lease {}\nfn main() -> (Lease, Ticket) {\n    let Lease {} = Lease {};\n    (Lease {}, Ticket {})\n}\n",
    ),
    (
        "top-lin-pair.ves",
        "linear struct Ticket {}\nlinear struct Pair {\n    a: Ticket,\n    b: Ticket\n}\nfn main() -> Ticket {\n    let p = Pair { a: Ticket {}, b: Ticket {} };\n    let Pair { a, b } = p;\n    let Ticket {} = a;\n    b\n}\n",
    ),
    (
        "top-lin-fields.ves",
        "linear struct Ticket {\n    id: u64\n}\nfn main() -> Ticket {\n    Ticket { id: 1 }\n}\n",
    ),
    (
        "top-lin-peek-pair.ves",
        "linear struct Ticket {}\nlinear struct Pair {\n    a: Ticket,\n    b: Ticket\n}\nfn look(in p: Pair) -> i64 {\n    match p {\n        Pair { a, b } => match a {\n            Ticket {} => 1,\n        },\n    }\n}\nfn main() -> Pair {\n    let p = Pair { a: Ticket {}, b: Ticket {} };\n    let _ = look(p);\n    p\n}\n",
    ),
    (
        "top-lin-owned-param.ves",
        "linear struct Ticket {}\nfn eat(sink t: Ticket) -> i64 {\n    match t {\n        Ticket {} => 3,\n    }\n}\nfn main() -> i64 {\n    eat(Ticket {})\n}\n",
    ),
    (
        "top-lin-namespace.ves",
        "linear struct Ticket {}\ncopy enum Other {\n    Ticket\n}\nfn main() -> Other {\n    Other::Ticket\n}\n",
    ),
    (
        "top-lin-view.ves",
        "linear struct Ticket {}\nfn main() -> ChunkSeq[Ticket] {\n    let mut s: ChunkSeq[Ticket] = ChunkSeq::new[Ticket]();\n    s.push(Ticket {});\n    match s.try_get(0) {\n        Option::Some(t) => match t {\n            Ticket {} => (),\n        },\n        Option::None => (),\n    }\n    s\n}\n",
    ),
    (
        "top-lin-wrapper.ves",
        "linear struct Ticket {}\nlinear enum Wrap {\n    Held { inner: Ticket },\n    Empty\n}\nfn main() -> i64 {\n    let o = Wrap::Held { inner: Ticket {} };\n    match o {\n        Wrap::Held { inner } => {\n            let Ticket {} = inner;\n            1\n        },\n        Wrap::Empty => 0,\n    }\n}\n",
    ),
    (
        "top-lin-guard.ves",
        "linear struct Ticket {}\nfn main() -> Ticket {\n    let t = Ticket {};\n    match t {\n        Ticket {} if false => Ticket {},\n        other => other,\n    }\n}\n",
    ),
    (
        "top-lin-result-seq.ves",
        "linear struct Ticket {}\nfn main() -> ChunkSeq[u64] {\n    ChunkSeq::new[u64]()\n}\n",
    ),
    (
        "top-lin-result-i32.ves",
        "linear struct Ticket {}\nfn main() -> i32 {\n    let Ticket {} = Ticket {};\n    let x: i32 = 5;\n    x\n}\n",
    ),
    (
        "top-lin-result-i128.ves",
        "linear struct Ticket {}\nfn main() -> i128 {\n    let Ticket {} = Ticket {};\n    let x: i128 = 5;\n    x\n}\n",
    ),
    (
        "top-lin-result-u8.ves",
        "linear struct Ticket {}\nfn main() -> (u8, bool) {\n    let Ticket {} = Ticket {};\n    (7, true)\n}\n",
    ),
    (
        "top-lin-many.ves",
        "linear struct Ticket {}\nfn b10() -> i64 {\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    0\n}\nfn b100() -> i64 {\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    0\n}\nfn b1000() -> i64 {\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    0\n}\nfn main() -> Ticket {\n    let _ = b1000();\n    let _ = b1000();\n    let _ = b1000();\n    let _ = b1000();\n    let _ = b100();\n    Ticket {}\n}\n",
    ),
    (
        "top-lin-exact.ves",
        "linear struct Ticket {}\nfn b10() -> i64 {\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    let Ticket {} = Ticket {};\n    0\n}\nfn b100() -> i64 {\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    let _ = b10();\n    0\n}\nfn b1000() -> i64 {\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    let _ = b100();\n    0\n}\nfn main() -> Ticket {\n    let _ = b1000();\n    let _ = b1000();\n    let _ = b1000();\n    let _ = b1000();\n    Ticket {}\n}\n",
    ),
];

/// The fuel of a linear `tool-facts top` case.
const TOP_LINEAR_FUEL: &str = "5000000";

/// The `tool-facts top` cases: the arguments after `tool-facts`.
const TOP_CASES: &[&[&str]] = &[
    &["top"],
    &["top", "--out", "{out}", "--source", "{dir}/top-ok.ves"],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-ok.ves",
        "--entry",
        "main",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-ok.ves",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-ok.ves",
        "--entry",
        "main",
        "--fuel",
        "abc",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-ok.ves",
        "--entry",
        "main",
        "--fuel",
        "18446744073709551616",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-ok.ves",
        "--entry",
        "main",
        "--fuel",
        "+100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-ok.ves",
        "--entry",
        "main",
        "--fuel",
        "0",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-ok.ves",
        "--entry",
        "nope",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-ok.ves",
        "--entry",
        "",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-ok.ves",
        "--entry",
        "--fuel",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-two.ves",
        "--entry",
        "go",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-two.ves",
        "--entry",
        "main",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-args.ves",
        "--entry",
        "main",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-args.ves",
        "--entry",
        "go",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-effect.ves",
        "--entry",
        "main",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-handled.ves",
        "--entry",
        "main",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-loop.ves",
        "--entry",
        "main",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-sum.ves",
        "--entry",
        "main",
        "--fuel",
        "100000",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-sum.ves",
        "--entry",
        "main",
        "--fuel",
        "40",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/broken.ves",
        "--entry",
        "main",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/unchecked.ves",
        "--entry",
        "main",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/not-utf8.ves",
        "--entry",
        "main",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/missing.ves",
        "--entry",
        "main",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{dir}/no-such-dir/facts.json",
        "--source",
        "{dir}/top-ok.ves",
        "--entry",
        "main",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-linear.ves",
        "--entry",
        "main",
        "--fuel",
        "100",
    ],
    &[
        "top",
        "--out",
        "{out}",
        "--source",
        "{dir}/top-linear.ves",
        "--entry",
        "go",
        "--fuel",
        "100",
    ],
];
/// At least this many `tool-facts top` cases must answer (not decline).
const MIN_TOOL_FACTS_TOP_ANSWERS: usize = 35;

/// `vesper tool-facts top` answers as recorded: the status, both streams and
/// the facts file with its measured time masked.
fn check_tool_facts_top(judge: &mut Judge) {
    let dir = judge.dir;
    let fixtures = dir.join("tool-facts-top");
    std::fs::create_dir_all(&fixtures).unwrap();
    tool_facts_fixtures(&fixtures);
    for (name, source) in TOP_FIXTURES.iter().chain(TOP_LINEAR_FIXTURES) {
        std::fs::write(fixtures.join(name), source).unwrap();
    }
    let fixtures_text = fixtures.to_string_lossy().into_owned();
    let out = dir.join("top-facts.json");
    let linear_cases: Vec<Vec<String>> = TOP_LINEAR_FIXTURES
        .iter()
        .map(|(name, _)| {
            ["top", "--out", "{out}", "--source"]
                .iter()
                .map(|a| a.to_string())
                .chain([
                    format!("{{dir}}/{name}"),
                    "--entry".to_string(),
                    "main".to_string(),
                    "--fuel".to_string(),
                    TOP_LINEAR_FUEL.to_string(),
                ])
                .collect()
        })
        .collect();
    let cases: Vec<Vec<String>> = TOP_CASES
        .iter()
        .map(|case| case.iter().map(|a| a.to_string()).collect())
        .chain(linear_cases)
        .collect();
    for case in &cases {
        let _ = std::fs::remove_file(&out);
        let template: Vec<String> = std::iter::once("tool-facts".to_string())
            .chain(case.iter().cloned())
            .collect();
        let args: Vec<String> = template
            .iter()
            .map(|a| {
                a.replace("{out}", &out.to_string_lossy())
                    .replace("{dir}", &fixtures_text)
            })
            .collect();
        let settle = Settle {
            outputs: vec![out.clone()],
            key: Some(template.join(" ")),
            tokens: vec![
                (out.to_string_lossy().into_owned(), "{out}"),
                (fixtures_text.clone(), "{dir}"),
            ],
            ..Settle::default()
        };
        judge.run(FAMILY_TOOL_FACTS_TOP, &args, dir, &settle);
    }
    eprintln!(
        "tool-facts top: {} answered, {} declined",
        judge.answered(FAMILY_TOOL_FACTS_TOP),
        judge
            .declined
            .get(FAMILY_TOOL_FACTS_TOP)
            .copied()
            .unwrap_or(0)
    );
    judge.assert_family(
        "tool-facts top",
        FAMILY_TOOL_FACTS_TOP,
        MIN_TOOL_FACTS_TOP_ANSWERS,
    );
}

/// What a helper check settles each command against: `vesper`
/// and the recorded answers (check), or the reference compiler that the
/// answers are recorded from (record), or a second run of the reference that
/// must repeat the recording (repeat). Paths under the repository and the
/// scratch directory are written as `$REPO` and `$DIR` in keys and answers,
/// so a recording does not hold where it ran.
struct Judge<'a> {
    cli: Option<&'a Compiler>,
    reference: Option<&'a Path>,
    /// A second run of the reference: expects the rows the first recorded.
    repeat: bool,
    repo: &'a Path,
    dir: &'a Path,
    families: &'a mut Families,
    problems: Vec<String>,
    answered: BTreeMap<String, usize>,
    declined: BTreeMap<String, usize>,
}

/// Whether a row's comparison with this answer is waived.
type Waive<'f> = dyn Fn(&Answer, &goldens::Row) -> bool + 'f;

/// How one command is settled.
#[derive(Default)]
struct Settle<'f> {
    /// Files the command writes; their bytes join its stdout in the row.
    outputs: Vec<PathBuf>,
    /// The comparison with the row (default: the whole answer).
    compare: Option<goldens::Compare>,
    /// Answers of `vesper` that count as declines besides its
    /// refusals.
    declined: Option<&'f dyn Fn(&Answer) -> bool>,
    /// Rows whose comparison is waived (the answer still counts).
    waive: Option<&'f Waive<'f>>,
    /// The key, when it is not the arguments (a template with `{out}`).
    key: Option<String>,
    /// Text of the answers to write as a token, besides the roots.
    tokens: Vec<(String, &'static str)>,
}

const ROOT_REPO: &str = "$REPO";
const ROOT_DIR: &str = "$DIR";
/// Separates stdout from the bytes of an output file in a row.
const OUTPUT_MARK: &[u8] = b"\n--- output file\n";
const OUTPUT_MISSING: &[u8] = b"<not written>";

/// The key of a run's measured time in a `top` facts document.
const ELAPSED_KEY: &[u8] = b"\"elapsed_ns\":";

/// `bytes` with each measured time (`"elapsed_ns":<digits>`) written as 0: it
/// differs on every run.
fn mask_elapsed(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at..].starts_with(ELAPSED_KEY) {
            out.extend_from_slice(ELAPSED_KEY);
            out.push(b'0');
            at += ELAPSED_KEY.len();
            while at < bytes.len() && bytes[at].is_ascii_digit() {
                at += 1;
            }
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    out
}

fn replace_bytes(hay: &[u8], needle: &[u8], with: &[u8]) -> Vec<u8> {
    if needle.is_empty() {
        return hay.to_vec();
    }
    let mut out = Vec::with_capacity(hay.len());
    let mut at = 0;
    while at < hay.len() {
        if hay[at..].starts_with(needle) {
            out.extend_from_slice(with);
            at += needle.len();
        } else {
            out.push(hay[at]);
            at += 1;
        }
    }
    out
}

impl<'a> Judge<'a> {
    fn new(
        cli: Option<&'a Compiler>,
        reference: Option<&'a Path>,
        repo: &'a Path,
        dir: &'a Path,
        families: &'a mut Families,
    ) -> Self {
        Judge {
            cli,
            reference,
            repeat: false,
            repo,
            dir,
            families,
            problems: Vec::new(),
            answered: BTreeMap::new(),
            declined: BTreeMap::new(),
        }
    }

    /// Whether answers are compared (as opposed to recorded or repeated).
    fn checking(&self) -> bool {
        self.cli.is_some()
    }

    fn portable(&self, bytes: &[u8], tokens: &[(String, &'static str)]) -> Vec<u8> {
        let mut out = bytes.to_vec();
        for (text, token) in tokens {
            out = replace_bytes(&out, text.as_bytes(), token.as_bytes());
        }
        // The scratch directory may sit under the repository: it goes first.
        for (root, token) in [(self.dir, ROOT_DIR), (self.repo, ROOT_REPO)] {
            out = replace_bytes(&out, root.to_string_lossy().as_bytes(), token.as_bytes());
        }
        mask_elapsed(&out)
    }

    /// Runs `args` in `cwd` on this judge's side and settles the answer with
    /// the row of `family`. `None`: `vesper` declined it.
    fn run(
        &mut self,
        family: &str,
        args: &[String],
        cwd: &Path,
        settle: &Settle,
    ) -> Option<Answer> {
        let answer = match (self.cli, self.reference) {
            (Some(cli), _) => {
                let mut argv = vec!["vesper".to_string()];
                argv.extend(args.iter().cloned());
                cli.prepared
                    .answer(&argv, cwd)
                    .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"))
            }
            (None, Some(exe)) => reference(exe, args, cwd),
            (None, None) => unreachable!("a judge needs a side"),
        };
        self.settle_answer(family, args, answer, settle)
    }

    /// Settles an already-computed `answer` with the row of `family`.
    /// `preloaded_outputs` holds bytes already read from temporary output files
    /// when executed in parallel.
    fn settle_answer(
        &mut self,
        family: &str,
        args: &[String],
        answer: Answer,
        settle: &Settle,
    ) -> Option<Answer> {
        self.settle_answer_with_outputs(family, args, answer, settle, None)
    }

    fn settle_answer_with_outputs(
        &mut self,
        family: &str,
        args: &[String],
        mut answer: Answer,
        settle: &Settle,
        preloaded_outputs: Option<Vec<Vec<u8>>>,
    ) -> Option<Answer> {
        let key = settle.key.clone().unwrap_or_else(|| args.join(" "));
        let key = String::from_utf8(self.portable(key.as_bytes(), &settle.tokens)).unwrap();
        if self.checking()
            && (is_decline(&answer, args) || settle.declined.is_some_and(|f| f(&answer)))
        {
            assert_ne!(
                args.first().map(String::as_str),
                Some("forge"),
                "declined {key}"
            );
            self.families.of(family).declined(&key);
            *self.declined.entry(family.to_string()).or_default() += 1;
            return None;
        }
        match preloaded_outputs {
            Some(outputs) => {
                for bytes in outputs {
                    answer.stdout.extend_from_slice(OUTPUT_MARK);
                    answer.stdout.extend_from_slice(&bytes);
                }
            }
            None => {
                for path in &settle.outputs {
                    answer.stdout.extend_from_slice(OUTPUT_MARK);
                    answer.stdout.extend_from_slice(
                        &std::fs::read(path).unwrap_or_else(|_| OUTPUT_MISSING.to_vec()),
                    );
                }
            }
        }
        answer.stdout = self.portable(&answer.stdout, &settle.tokens);
        answer.stderr = self.portable(&answer.stderr, &settle.tokens);
        let comparing = self.checking() || self.repeat;
        let goldens = self.families.of(family);
        if comparing {
            let waived = settle
                .waive
                .is_some_and(|f| goldens.row(&key).is_some_and(|row| f(&answer, row)));
            if waived {
                goldens.declined(&key);
            } else if let Some(report) = goldens.expect_as(
                &key,
                &answer,
                settle.compare.unwrap_or(goldens::Compare::Whole),
            ) {
                let what = if self.repeat {
                    "the answer is not repeatable: "
                } else {
                    "vesper "
                };
                self.problems
                    .push(format!("{what}{report}\n=== answered\n{}", show(&answer)));
            }
        } else {
            goldens.record(&key, &answer);
        }
        *self.answered.entry(family.to_string()).or_default() += 1;
        Some(answer)
    }

    /// Runs `args` on this judge's side without recording or comparing the
    /// answer: a probe of what a case needs to know (the spans of a fallback).
    fn probe(&self, args: &[String], cwd: &Path) {
        match (self.cli, self.reference) {
            (Some(cli), _) => {
                let mut argv = vec!["vesper".to_string()];
                argv.extend(args.iter().cloned());
                let _ = cli.prepared.answer(&argv, cwd);
            }
            (None, Some(exe)) => {
                reference(exe, args, cwd);
            }
            (None, None) => unreachable!("a judge needs a side"),
        }
    }

    /// The key of a command given as a template: the arguments joined, with
    /// the roots written as tokens.
    fn template_key(&self, template: &[String]) -> String {
        String::from_utf8(self.portable(template.join(" ").as_bytes(), &[])).unwrap()
    }

    /// Commands answered (not declined) in `family`.
    fn answered(&self, family: &str) -> usize {
        self.answered.get(family).copied().unwrap_or(0)
    }

    /// Fails on the problems found; in check mode also when fewer than
    /// `minimum` commands of `family` were answered.
    fn assert_family(&self, what: &str, family: &str, minimum: usize) {
        assert!(
            self.problems.is_empty(),
            "{} {what} answers differ from the recorded ones:\n{}",
            self.problems.len(),
            self.problems
                .iter()
                .take(MAX_SHOWN)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
        if self.checking() {
            assert!(
                self.answered(family) >= minimum,
                "only {} {what} commands answered, fewer than {minimum}",
                self.answered(family)
            );
        }
    }
}

/// One command of the main corpus loop: where it runs, its arguments, and
/// the answers family it belongs to.
struct Case {
    cwd: PathBuf,
    args: Vec<String>,
    family: String,
}

/// The answers family of a command: its arguments without the source or
/// package path, each token without its leading dashes, joined by `-`
/// (`emit --emit hir --no-ast-opt` is `emit-emit-hir-no-ast-opt`), any other
/// character replaced by `_` so the family is a file name.
fn family_of(args: &[String], packages: &[String]) -> String {
    args.iter()
        .filter(|a| a.starts_with('-') || !(a.contains(".ves") || packages.contains(a)))
        .map(|a| a.trim_start_matches('-'))
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Every case of the main loop: the corpus sources, their syntax-error
/// copies (written to `dir/broken/<source>`, so a case's key does not depend
/// on the corpus order), the package directories, the `.vsys` packages and
/// the option cases.
fn main_cases(repo: &Path, dir: &Path) -> Vec<Case> {
    let sources = corpus(repo);
    let packages = package_dirs(repo);
    let case = |cwd: &Path, args: Vec<String>| Case {
        family: family_of(&args, &packages),
        cwd: cwd.to_path_buf(),
        args,
    };
    let mut cases: Vec<Case> = sources
        .iter()
        .flat_map(|s| commands(s).into_iter().map(|c| case(repo, c)))
        .collect();
    for rel in &sources {
        let mut text = std::fs::read(repo.join(rel)).unwrap();
        text.extend_from_slice(SYNTAX_ERROR.as_bytes());
        let broken = dir.join(BROKEN_DIR).join(rel);
        std::fs::create_dir_all(broken.parent().unwrap()).unwrap();
        std::fs::write(&broken, text).unwrap();
        cases.extend(
            commands(&format!("{BROKEN_DIR}/{rel}"))
                .into_iter()
                .map(|c| case(dir, c)),
        );
    }
    cases.extend(
        packages
            .iter()
            .flat_map(|p| package_commands(p).into_iter().map(|c| case(repo, c))),
    );
    cases.extend(VSYS_PACKAGES.iter().flat_map(|p| {
        [vec!["check", *p], vec!["check", *p, "--json"]]
            .into_iter()
            .map(|c| c.iter().map(|a| a.to_string()).collect::<Vec<_>>())
            .map(|c| Case {
                cwd: repo.to_path_buf(),
                family: VSYS_FAMILY.to_string(),
                args: c,
            })
    }));
    cases.extend(OPTION_CASES.iter().map(|c| Case {
        cwd: repo.to_path_buf(),
        family: OPTIONS_FAMILY.to_string(),
        args: c.iter().map(|a| a.to_string()).collect(),
    }));
    cases
}

/// The answers of each family, opened on first use.
struct Families(BTreeMap<String, goldens::Goldens>);

impl Families {
    fn of(&mut self, family: &str) -> &mut goldens::Goldens {
        self.0
            .entry(family.to_string())
            .or_insert_with(|| goldens::Goldens::open(GOLDEN_SUITE, family))
    }
}

/// Every helper check, on the side `judge` runs.
fn run_helpers(judge: &mut Judge) {
    check_rewritten_ir(judge);
    check_tensor_programs(judge);
    check_bpf_programs(judge);
    check_wasm_programs(judge);
    check_export_refusals(judge);
    check_tee_refusals(judge);
    check_verified_programs(judge);
    check_verified_words(judge);
    check_call_modes(judge);
    check_forge_inputs(judge);
    check_forge_programs(judge);
    check_doc_json(judge);
    check_tool_facts(judge);
    check_tool_facts_top(judge);
}

/// The key of a plain `check` of a corpus source: the one command whose
/// recorded exit tells whether the source is a valid program.
fn plain_check_source(args: &[String]) -> Option<&str> {
    match args {
        [check, source] if check == "check" => Some(source),
        _ => None,
    }
}

/// Exercise checked package lint separately from standalone syntax lint.
/// A prebuilt Stage 2 component can be supplied for focused local reruns.
#[test]
#[ignore = "focused Stage 2 package lint run"]
fn typed_package_lint() {
    with_large_stack(|| {
        let dir = fresh("typed-package");
        let bytes = match std::env::var_os("VESPER_STAGE2_LINT_CLI") {
            Some(path) => std::fs::read(path).unwrap(),
            None => {
                let stage = stage_a(&dir);
                stage
                    .build_wide(
                        &dir,
                        &[CLI_PACKAGE, "/out/vesper-cli.wasm"],
                        &dir.join("vesper-cli.wasm"),
                    )
                    .unwrap()
            }
        };
        let cli = Compiler::new("vesper-cli", bytes, None);
        let lint = |cwd: &Path, file: &str| {
            // Package lint checks the graph before constructing the typed catalog.
            const PACKAGE_LINT_FUEL: u64 = 400_000_000_000;
            let args = ["vesper", "lint", file, "--json"].map(str::to_owned);
            let answer = cli
                .prepared
                .answer_with_budget(&args, cwd, &[], PACKAGE_LINT_FUEL)
                .unwrap();
            let report = String::from_utf8(answer.stdout).unwrap();
            eprintln!("{file}: {} diagnostics", report.matches("\"code\"").count());
            report
        };
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("Loom.toml"),
            r#"[package]
name = "@test/typed-lint"
version = "0.1.0"
edition = "2026"
"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("src/dep.ves"),
            "pub fn number() -> i64 { 1 }\npub fn unrelated(y: i64) -> bool { y == y }\n",
        )
        .unwrap();
        const PADDING_LINES: usize = 9000;
        let source = "// keep\n".repeat(PADDING_LINES)
            + "use self::dep::{number};\npub fn main() -> bool { let x = number(); x == x }\n";
        let start = source.find("x == x").unwrap();
        let end = start + "x == x".len();
        std::fs::write(dir.join("src/lib.ves"), source).unwrap();
        let report = lint(&dir, "src/lib.ves");
        assert!(report.contains("\"skipped\": []"), "{report}");
        assert!(report.contains("\"unavailable\": []"), "{report}");
        assert!(report.contains("L0601"));
        assert!(report.contains(&format!("\"start\": {start}")));
        assert!(report.contains(&format!("\"end\": {end}")));
        assert!(!report.contains("unrelated"));
        // Exercise a non-root module with the backend's unchanged encoder.
        std::fs::copy(
            repo().join("packages/vesper-wasm-backend/src/enc.ves"),
            dir.join("src/enc.ves"),
        )
        .unwrap();
        std::fs::write(
            dir.join("src/lib.ves"),
            "use self::enc::{uleb_size};\npub fn main() -> u64 { uleb_size(1) }\n",
        )
        .unwrap();
        let backend = lint(&dir, "src/enc.ves");
        assert!(backend.contains("\"skipped\": []"), "{backend}");
        assert!(backend.contains("\"unavailable\": []"), "{backend}");
        assert!(backend.contains("L0101"), "{backend}");

        // Like String::new, the checked UTF-8 constructor has a closed,
        // empty effect row. Its borrowed input is still a caller read.
        std::fs::write(
            dir.join("src/lib.ves"),
            "pub fn decode(in bytes: Slice[u8]) -> Option[String] { String::from_utf8(in bytes) }\n",
        )
        .unwrap();
        let decoded = lint(&dir, "src/lib.ves");
        assert!(decoded.contains("\"status\": \"checked\""), "{decoded}");
        assert!(decoded.contains("\"skipped\": []"), "{decoded}");
        assert!(decoded.contains("\"unavailable\": []"), "{decoded}");

        // Generic methods still fall outside the lint facts surface. A
        // successful catalog must retain the original decline in both places.
        let catalog = fresh("typed-catalog");
        std::fs::create_dir_all(catalog.join("src")).unwrap();
        std::fs::copy(dir.join("Loom.toml"), catalog.join("Loom.toml")).unwrap();
        std::fs::write(
            catalog.join("src/lib.ves"),
            "pub fn number() -> i64 { 1 }\npub fn unrelated(y: i64) -> bool { y == y }\n\
             pub struct Holder { value: i64 }\nimpl Holder {\n\
             pub fn identity[T](sink x: T) -> T { x }\n}\n",
        )
        .unwrap();
        let partial = lint(&catalog, "src/lib.ves");
        assert!(partial.contains("L0601"), "{partial}");
        for field in ["reason", "detail"] {
            let prefix = format!("\"{field}\": \"lint: typed package catalog only");
            assert!(
                partial.lines().any(|line| {
                    line.contains(&prefix)
                        && line.contains(" / lint fact extraction declined (code 1)")
                }),
                "{partial}"
            );
        }
    });
}

/// Check the JSON detail on both invalid graphs and partial reports.
#[test]
#[ignore = "focused Stage 2 package lint run"]
fn typed_package_lint_exposes_decline_reasons() {
    with_large_stack(|| {
        let dir = fresh("typed-package-decline");
        let bytes = match std::env::var_os("VESPER_STAGE2_LINT_CLI") {
            Some(path) => std::fs::read(path).unwrap(),
            None => {
                let stage = stage_a(&dir);
                stage
                    .build_wide(
                        &dir,
                        &[CLI_PACKAGE, "/out/vesper-cli.wasm"],
                        &dir.join("vesper-cli.wasm"),
                    )
                    .unwrap()
            }
        };
        let cli = Compiler::new("vesper-cli", bytes, None);
        const PACKAGE_LINT_FUEL: u64 = 400_000_000_000;
        let lint = |cwd: &Path, file: &str| {
            let args = ["vesper", "lint", file, "--json"].map(str::to_owned);
            let answer = cli
                .prepared
                .answer_with_budget(&args, cwd, &[], PACKAGE_LINT_FUEL)
                .unwrap();
            String::from_utf8(answer.stdout).unwrap()
        };

        // Invalid graphs fail before the per-file policy report exists.
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("Loom.toml"),
            r#"[package]
name = "@test/decline-lint"
version = "0.1.0"
edition = "2026"
"#,
        )
        .unwrap();
        std::fs::write(dir.join("src/bad.ves"), "pub fn broken() -> i64 { true }\n").unwrap();
        std::fs::write(
            dir.join("src/lib.ves"),
            "use self::bad::{broken};\npub fn main() -> i64 { broken() }\n",
        )
        .unwrap();
        let broken_report = lint(&dir, "src/lib.ves");
        assert!(
            broken_report.contains("\"status\":\"invalid\""),
            "expected rejection of the ill-typed dependency: {broken_report}"
        );
        assert!(
            broken_report.contains("\"detail\":\"graph check failed: dh_lint_graph_check\""),
            "expected specific graph-check sub-phase decline reason: {broken_report}"
        );

        // 2. Full-package Wasm backend graph probe: `cfg.ves` must expose
        //    concrete decline detail when falling back to partial/syntax-only analysis.
        let wasm_report = lint(&repo(), "packages/vesper-wasm-backend/src/cfg.ves");
        assert!(
            wasm_report.contains("\"detail\":"),
            "expected decline detail on wasm-backend cfg.ves: {wasm_report}"
        );
        assert!(
            !wasm_report.contains("checked module source map unavailable"),
            "generic source map decline should be replaced by specific sub-phase reason: {wasm_report}"
        );

        // The TUF graph includes crypto and Unicode dependencies. Its file
        // report fits the function budget even when the joined graph does not.
        let fetch = lint(&repo(), "crates/vesper-loom-tuf/vesper/src/fetch.ves");
        assert!(fetch.contains("\"status\": \"checked\""), "{fetch}");
        assert!(fetch.contains("\"skipped\": []"), "{fetch}");
        assert!(fetch.contains("\"unavailable\": []"), "{fetch}");
        assert!(!fetch.contains("\"work\": 0"), "{fetch}");
    });
}

const PARKED_CLAUSE: &str = r#"linear effect Ask { fn ask() -> i64; }
pub fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => x,
        ask(k) => {
            let mut i: i64 = 0;
            loop {
                if i == 1000000 { break; }
                let scratch = ChunkSeq::with_capacity[u8](64);
                if scratch.len() == 0 { i = wrapping_add(i, 1); }
            }
            wrapping_add(k(i), 1)
        },
    }
}"#;
const WASM_PAGE_BYTES: usize = 65536;
const LOOP_MEMORY_PAGES: usize = 66;
const LOOP_MEMORY_BYTES: usize = LOOP_MEMORY_PAGES * WASM_PAGE_BYTES;

/// Compile through the actual CLI, including its component encoder. Run the
/// resulting artifacts under the pinned Wasmtime CLI so Preview 3, the
/// stack-switching proposal and hard memory limits are exercised together.
#[test]
#[ignore = "focused run, also covered by cli_front_answers_as_recorded with its existing CLI"]
fn wasm_component_targets() {
    let Some(runtime) = wasmtime_cli_bin() else {
        eprintln!("skipped: set WASMTIME_BIN to run component acceptance");
        return;
    };
    with_large_stack(move || {
        let dir = fresh("wasm-targets");
        let out = dir.join("vesper-cli.wasm");
        let stage = stage_a(&dir);
        // Exercise both address spaces. With more than 16 flat parameters
        // the list and its strings arrive through a spilled argument record.
        let package = dir.join("wide");
        std::fs::create_dir_all(package.join("src")).unwrap();
        std::fs::write(
            package.join("Loom.toml"),
            r#"[package]
name = "@test/wide"
version = "0.1.0"
edition = "2026"
"#,
        )
        .unwrap();
        let wide = dir.join("wide.wasm");
        std::fs::write(
            package.join("src/main.ves"),
            "pub fn main(sink xs: ChunkSeq[String]) -> ChunkSeq[String] { xs }",
        )
        .unwrap();
        stage
            .build_wide(&dir, &["/out/wide", "/out/wide.wasm"], &wide)
            .unwrap();
        // Both input and result cross page boundaries. The cap also
        // excludes a static GiB reservation in either linear memory.
        const WIDE_LIMIT: usize = 8 * 1024 * 1024;
        const LARGE_STRING: usize = 256 * 1024;
        check_repeated_echo(&wide, WIDE_LIMIT, LARGE_STRING);
        let core = stage
            .build_wide_core(
                &dir,
                &["/out/wide", "/out/echo-core.wasm"],
                &dir.join("echo-core.wasm"),
            )
            .unwrap();
        check_wide_allocations(&core);
        // A non-tail resume requires WasmFX. The stdin transfer reuses
        // the canonical window before the guest observes the input slice.
        std::fs::write(
            package.join("src/main.ves"),
            r#"linear effect Ask { fn ask() -> i64; }
linear effect Stdin { fn read_byte() -> i64; }
pub fn main(in bytes: Slice[u8]) -> i64 eff [Stdin] {
    let n = handle Ask in { Ask::ask() } with {
        return x => x,
        ask(k) => wrapping_add(k(40), 1),
    };
    let b = Stdin::read_byte();
    if bytes.try_get(1).unwrap_or(0) == 255 { wrapping_add(n, b) } else { -9 }
}"#,
        )
        .unwrap();
        stage
            .build_wide_preview3(&dir, &["/out/wide", "/out/wide.wasm"], &wide)
            .unwrap();
        let input = dir.join("wide-input");
        std::fs::write(&input, [1]).unwrap();
        let mixed = Command::new(&runtime)
            .arg("run")
            .args(RUN_P3)
            .args(["-W", &format!("max-memory-size={WIDE_LIMIT}")])
            .args(["--invoke", "main([0,255])"])
            .arg(&wide)
            .stdin(std::fs::File::open(&input).unwrap())
            .output()
            .unwrap();
        assert!(
            mixed.status.success(),
            "{}",
            String::from_utf8_lossy(&mixed.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&mixed.stdout).trim(), "42");
        std::fs::write(
            package.join("src/main.ves"),
            "linear effect Stdin { fn read_byte() -> i64; } pub fn main() -> i64 eff [Stdin] { Stdin::read_byte() }",
        )
        .unwrap();
        stage
            .build_wide(&dir, &["/out/wide", "/out/wide.wasm"], &wide)
            .unwrap();
        let read = Command::new(&runtime)
            .args(["run", "-W", &format!("max-memory-size={WIDE_LIMIT}")])
            .args(["--invoke", "main()"])
            .arg(&wide)
            .stdin(std::fs::File::open(input).unwrap())
            .output()
            .unwrap();
        assert!(
            read.status.success(),
            "{}",
            String::from_utf8_lossy(&read.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&read.stdout).trim(), "1");
        let manifest = package.join("Loom.toml");
        let original = std::fs::read(&manifest).unwrap();
        std::fs::write(
            &manifest,
            r#"[package]
name = "@test/wide"
version = "0.1.0"
edition = "2026"
capability_ceiling = ["Fail","Alloc","Ffi[StdEnv]","Ffi[StdFs]"]

[dependencies]
"@vesper-std/env" = { version = "^0.1", path = "/repo/packages/vesper-std/env" }
"@vesper-std/fs" = { version = "^0.1", path = "/repo/packages/vesper-std/fs" }"#,
        )
        .unwrap();
        std::fs::write(
            package.join("src/main.ves"),
            r#"use @vesper-std/env::{var};
use @vesper-std/fs::{write_path, read_path, create_dir, remove_dir_all, IoError};
pub fn main(in bytes: Slice[u8]) -> u64 eff [Ffi[StdEnv], Ffi[StdFs]] {
    let path = match var(in "TEST_PATH") {
        Option::Some(p) => p,
        Option::None => return 99,
    };
    handle Fail[IoError] in {
        write_path(in path.as_bytes(), in bytes);
        create_dir(in "wide-dir");
        create_dir(in "wide-dir/nested");
        write_path(in "wide-dir/nested/file".as_bytes(), in bytes);
        remove_dir_all(in "wide-dir");
        read_path(in path.as_bytes()).len()
    } with {
        return n => n,
        raise(_, _) => 100,
    }
}"#,
        )
        .unwrap();
        for preview3 in [false, true] {
            let args = &["/out/wide", "/out/wide.wasm"];
            let mut run = Command::new(&runtime);
            run.current_dir(&dir).arg("run");
            if preview3 {
                stage.build_wide_preview3(&dir, args, &wide).unwrap();
                run.args(RUN_P3);
            } else {
                stage.build_wide(&dir, args, &wide).unwrap();
            }
            let result = run
                .args(["-W", &format!("max-memory-size={WIDE_LIMIT}")])
                .args([
                    "--dir",
                    ".",
                    "--env",
                    "TEST_PATH=wide-λ.txt",
                    "--invoke",
                    "main([0,255,42])",
                ])
                .arg(&wide)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), "3");
            let path = dir.join("wide-λ.txt");
            assert!(!dir.join("wide-dir").exists());
            assert_eq!(std::fs::read(&path).unwrap(), [0, 255, 42]);
            std::fs::remove_file(path).unwrap();
        }
        std::fs::write(manifest, original).unwrap();
        // The portable driver restores a CPS suffix. The CLI exercises
        // the same program with native stack switching below.
        std::fs::write(package.join("src/main.ves"), PARKED_CLAUSE).unwrap();
        stage
            .build(&dir, &["/out/wide", "/out/wide.wasm"], &wide)
            .unwrap();
        let restored = Command::new(&runtime)
            .args(["run", "-W", &format!("max-memory-size={LOOP_MEMORY_BYTES}")])
            .args(["--invoke", "main()"])
            .arg(&wide)
            .output()
            .unwrap();
        assert!(
            restored.status.success(),
            "{}",
            String::from_utf8_lossy(&restored.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&restored.stdout).trim(), "1000001");
        for (source, call, expected) in [
            (
                "pub fn main(a: u8, b: i16, c: i32, d: u64, e: f32, f: f64, g: bool, h: i16, i: i16, j: i16, k: i16, l: i16, m: i16, n: i16, o: i16, sink xs: ChunkSeq[String]) -> ChunkSeq[String] { xs }",
                r#"main(1,2,3,4,0.0,0.0,true,0,0,0,0,0,0,0,0,["λ",""])"#,
                r#"["λ", ""]"#,
            ),
            (
                "pub fn main(sink xs: ChunkSeq[ChunkSeq[i32]]) -> ChunkSeq[ChunkSeq[i32]] { xs }",
                "main([[1,-2],[],[3]])",
                "[[1, -2], [], [3]]",
            ),
        ] {
            std::fs::write(package.join("src/main.ves"), source).unwrap();
            stage
                .build_wide(&dir, &["/out/wide", "/out/wide.wasm"], &wide)
                .unwrap();
            let result = Command::new(&runtime)
                .args(["run", "--invoke", call])
                .arg(&wide)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{call}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), expected);
        }
        let bytes = stage
            .build_wide(&dir, &[CLI_PACKAGE, "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building {CLI_PACKAGE}:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));
        check_components(&cli, &dir, &runtime);
        let repo = repo();
        let mut families = Families(BTreeMap::new());
        let mut judge = Judge::new(Some(&cli), None, &repo, &dir, &mut families);
        check_wasm_programs(&mut judge);
        for goldens in families.0.values_mut() {
            goldens.finish();
        }
    });
}

const RUN_P3: &[&str] = &[
    "-W",
    "stack-switching=y",
    "-W",
    "component-model-async=y",
    "-S",
    "p3",
];
fn check_components(cli: &Compiler, dir: &Path, runtime: &Path) {
    const PREVIEW_3: &str = "wasm32-wasip3";
    // The entry starts with 65 pages. Give it only one more page, much
    // less than a million allocations, even for a one-word record.
    const MEMORY_LIMIT_BYTES: usize = LOOP_MEMORY_BYTES;
    let memory_limit = format!("max-memory-size={MEMORY_LIMIT_BYTES}");
    const RESOURCE: &str = "app.wasm";
    let artifact = dir.join(RESOURCE);
    let compile = |source: &str, target: &str| {
        let args = [
            "vesper", "build", "--target", target, source, "-o", RESOURCE,
        ]
        .map(str::to_owned);
        cli.prepared
            .answer(&args, dir)
            .unwrap_or_else(|e| panic!("{args:?}: {e}"))
    };
    let build = |source: &str, target: &str| {
        std::fs::write(dir.join("program.ves"), source).unwrap();
        let answer = compile("program.ves", target);
        assert_eq!(
            answer.code,
            0,
            "{source}: {}",
            String::from_utf8_lossy(&answer.stderr)
        );
    };
    let run = |flags: &[&str], call: &str, input: &[u8], expected: &str| {
        let stdin = dir.join("input");
        std::fs::write(&stdin, input).unwrap();
        let mut guest = Command::new(runtime);
        guest.current_dir(dir).arg("run").args(flags);
        if !call.is_empty() {
            guest.args(["--invoke", call]);
        }
        let result = guest
            .arg(&artifact)
            .stdin(std::fs::File::open(&stdin).unwrap())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{guest:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&result.stdout).trim(),
            expected,
            "{guest:?}"
        );
    };
    // An independent WASI instance can already own the first staging
    // name. A successful build must leave that writer's file untouched.
    let occupied = dir.join(".vst-0000000000000000.tmp");
    let other_writer = b"another compiler";
    std::fs::write(&occupied, other_writer).unwrap();
    build(
        r#"fn main(in values: Slice[u8], in numbers: ChunkSeq[i64]) -> u64 {
    wrapping_add(values.len(), numbers.len())
}"#,
        WASM_TARGET,
    );
    run(&[], "main([4,6,7],[2,-1])", b"", "5");
    assert_eq!(std::fs::read(&occupied).unwrap(), other_writer);
    std::fs::remove_file(&occupied).unwrap();
    run(&[], "main([],[])", b"", "0");
    // Two independent stores can pick the same staging name and publish
    // to the same destination. Either result must be a complete component.
    let alternate = "other.ves";
    std::fs::write(dir.join(alternate), "fn main() -> i64 { 42 }").unwrap();
    let original = std::fs::read(&artifact).unwrap();
    assert_eq!(compile(alternate, WASM_TARGET).code, 0);
    let other = std::fs::read(&artifact).unwrap();
    assert_ne!(original, other);
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| compile(alternate, WASM_TARGET));
        assert_eq!(compile("program.ves", WASM_TARGET).code, 0);
        assert_eq!(writer.join().unwrap().code, 0);
    });
    let published = std::fs::read(&artifact).unwrap();
    assert!(published == original || published == other);
    for entry in std::fs::read_dir(dir).unwrap() {
        assert!(
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".vst-")
        );
    }
    for (source, call, result) in [
        (
            "fn main(sink xs: ChunkSeq[ChunkSeq[i32]]) -> ChunkSeq[ChunkSeq[i32]] { xs }",
            "main([[0],[],[-42,12]])",
            "[[0], [], [-42, 12]]",
        ),
        (
            "copy struct Reading { value: i16, on: bool }
fn main(sink xs: ChunkSeq[Reading]) -> ChunkSeq[Reading] { xs }",
            "main([{value:-17,on:true}])",
            "[{value: -17, on: true}]",
        ),
        (
            "copy enum Token { Empty, Count(i64), Flag(bool) }
fn main(sink xs: ChunkSeq[Token]) -> ChunkSeq[Token] { xs }",
            "main([empty,count(-42),flag(true)])",
            "[empty, count(-42), flag(true)]",
        ),
        (
            "fn main(sink xs: ChunkSeq[String]) -> ChunkSeq[String] { xs }",
            r#"main(["ab","","λ"])"#,
            r#"["ab", "", "λ"]"#,
        ),
        (
            "enum Items { Empty, Values(ChunkSeq[i16]) }
fn main(sink xs: ChunkSeq[i16]) -> Items { Items::Values(xs) }",
            "main([1,-2])",
            "values([1, -2])",
        ),
        (
            "fn main() -> ChunkSeq[i64] {
    let mut xs = ChunkSeq::new[i64]();
    xs.push(41);
    xs.push(42);
    xs
}",
            "main()",
            "[41, 42]",
        ),
    ] {
        build(source, WASM_TARGET);
        run(&[], call, b"", result);
    }
    build(
        r#"fn main(in xs: ChunkSeq[ChunkSeq[i32]]) -> i64 {
    match xs.try_get(1) {
        Option::Some(row) => wrapping_i64(row.try_get(0).unwrap_or(0)),
        Option::None => -1,
    }
}"#,
        WASM_TARGET,
    );
    run(&[], "main([[0],[-42]])", b"", "-42");
    build(
        r#"copy struct Reading { value: i16, on: bool }
fn main(in xs: Slice[Reading]) -> i64 {
    match xs.try_get(1) {
        Option::Some(r) => if r.on { wrapping_i64(r.value) } else { -1 },
        Option::None => -2,
    }
}"#,
        WASM_TARGET,
    );
    run(
        &[],
        "main([{value:3,on:false},{value:-42,on:true}])",
        b"",
        "-42",
    );
    build(
        r#"fn main(sink xs: ChunkSeq[i64]) -> i64 {
    let mut ys = xs;
    match ys.try_get_mut(1) {
        Option::Some(n) => n = wrapping_add(n, 1),
        Option::None => return -1,
    }
    ys.try_get(1).unwrap_or(0)
}"#,
        WASM_TARGET,
    );
    run(&[], "main([0,41])", b"", "42");
    // Fifteen scalars plus a pointer/length pair force indirect lowering.
    build(
        r#"fn main(a0: i64, a1: i64, a2: i64, a3: i64, a4: i64, a5: i64, a6: i64, a7: i64, a8: i64, a9: i64, a10: i64, a11: i64, a12: i64, a13: i64, a14: i64, in xs: Slice[i16]) -> i64 {
    match xs.try_get(1) { Option::Some(n) => wrapping_add(a14, wrapping_i64(n)), Option::None => 0, }
}"#,
        WASM_TARGET,
    );
    run(
        &[],
        "main(0,0,0,0,0,0,0,0,0,0,0,0,0,0,50,[1,-8])",
        b"",
        "42",
    );

    // Growth may pin the buffer but must not pin later scratch with it.
    build(
        r#"fn main() -> i64 {
    let mut live = ChunkSeq::new[u8]();
    let mut i: u64 = 0;
    loop {
        if i == 512 { break; }
        live.push(42);
        let mut tmp = ChunkSeq::new[u8]();
        tmp.resize(40000, 9);
        if tmp.try_get(i).unwrap_or(0) != 9 { return -1; }
        i = wrapping_add(i, 1);
    }
    if live.try_get(511).unwrap_or(0) == 42 { 512 } else { -2 }
}"#,
        WASM_TARGET,
    );
    run(&["-W", &memory_limit], "main()", b"", "512");
    // Suspension precedes the loop. The return path resumes the clause
    // after scratch reclamation. Both CLI targets can emit WasmFX.
    const RUN_FX: &[&str] = &["-W", "stack-switching=y"];
    for (target, flags) in [(WASM_TARGET, RUN_FX), (PREVIEW_3, RUN_P3)] {
        build(
            r#"linear effect Ask { fn ask() -> i64; }
copy struct Pair { first: i64, second: i64 }
fn main() -> i64 {
    handle Ask in {
        let mut p = Pair { first: 0, second: Ask::ask() };
        loop {
            if p.first == 1000000 { break; }
            p = Pair { first: wrapping_add(p.first, p.second), second: p.second };
        }
        p.first
    } with {
        return x => x,
        ask(k) => wrapping_add(k(1), 1),
    }
}"#,
            target,
        );
        let limited = [flags, &["-W", memory_limit.as_str()]].concat();
        run(&limited, "main()", b"", "1000001");
        // Fresh sequence storage is local to the resumed computation.
        build(
            r#"linear effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    handle Ask in {
        let step = Ask::ask();
        let mut i: i64 = 0;
        loop {
            if i == 1000000 { break; }
            let scratch = ChunkSeq::with_capacity[u8](64);
            if scratch.len() == 0 { i = wrapping_add(i, step); }
        }
        i
    } with {
        return x => x,
        ask(k) => wrapping_add(k(1), 1),
    }
}"#,
            target,
        );
        run(&limited, "main()", b"", "1000001");
        // The continuation stays parked until the clause loop exits.
        build(PARKED_CLAUSE, target);
        run(&limited, "main()", b"", "1000001");
    }
    for source in [
        // A surviving borrowed view must remain valid through compaction.
        r#"fn count(in xs: Slice[i64]) -> i64 {
    let mut bytes = ChunkSeq::new[i64]();
    let mut i = 0;
    loop {
        if i == 1000000 { break; }
        if i % 2 == 0 {
            bytes.push(i);
        } else {
            if bytes.try_get(0).unwrap_or(-1) != wrapping_sub(i, 1) { return -1; }
            bytes = ChunkSeq::new[i64]();
        }
        i = wrapping_add(i, xs.try_get(0).unwrap_or(-1));
    }
    i
}
fn main() -> i64 {
    let mut xs = ChunkSeq::new[i64]();
    xs.push(1);
    count(in xs.as_slice())
}"#,
        r#"fn main() -> i64 {
    let mut bytes = ChunkSeq::new[i64]();
    let mut i = 0;
    loop {
        if i == 1000000 { break; }
        if i % 2 == 0 {
            bytes.push(i);
        } else {
            if bytes.try_get(0).unwrap_or(-1) != wrapping_sub(i, 1) { return -1; }
            bytes = ChunkSeq::new[i64]();
        }
        i = wrapping_add(i, 1);
    }
    i
}"#,
        r#"fn main() -> i64 {
    let mut text = String::with_capacity(8);
    text.push_str("ABCDEFGH");
    let mut i = 0;
    loop {
        if i == 1000000 { break; }
        if i < 2 { text.push_str("12345678"); }
        let mut tmp = ChunkSeq::new[i64]();
        tmp.push(i);
        i = wrapping_add(tmp.try_get(0).unwrap_or(0), 1);
    }
    if text == "ABCDEFGH1234567812345678" { i } else { -1 }
}"#,
        r#"fn advance(in xs: Slice[i64]) -> i64 {
    let mut i = 0;
    loop {
        if i == 1000000 { break; }
        let mut tmp = ChunkSeq::new[i64]();
        tmp.push(i);
        i = wrapping_add(tmp.try_get(0).unwrap_or(0), xs.try_get(0).unwrap_or(2));
    }
    i
}
fn main() -> i64 {
    let mut xs = ChunkSeq::new[i64]();
    xs.push(1);
    advance(in xs.as_slice())
}"#,
        r#"copy struct Pair { first: i64, second: i64 }
fn count(inout p: Pair) {
    loop {
        if p.first == 1000000 { break; }
        p = Pair { first: wrapping_add(p.first, p.second), second: 1 };
    }
}
fn main() -> i64 {
    let mut p = Pair { first: 0, second: 1 };
    count(inout p);
    p.first
}"#,
        r#"linear effect Counter { fn next() -> i64; }
copy struct Pair { first: i64, second: i64 }
fn main() -> i64 {
    handle Counter state s = Pair { first: 0, second: 1 } in {
        loop {
            if Counter::next() == 1000000 { break; }
        }
    } with {
        return (x, s) => s.first,
        next(s, k) => {
            let n = wrapping_add(s.first, s.second);
            k(n, Pair { first: n, second: 1 })
        },
    }
}"#,
        r#"fn main() -> i64 {
    let mut live = ChunkSeq::new[i64]();
    live.push(0);
    let mut i = 0;
    loop {
        if i == 1000000 { break; }
        if i < 64 { live.push(wrapping_add(i, 1)); }
        let mut scratch = ChunkSeq::new[i64]();
        scratch.push(i);
        i = wrapping_add(scratch.try_get(0).unwrap_or(0), 1);
    }
    if live.try_get(64).unwrap_or(-1) == 64 { i } else { -1 }
}"#,
        r#"fn main() -> i64 {
    let mut i = 0;
    loop {
        if i == 1000000 { break; }
        let mut tmp = ChunkSeq::new[i64]();
        tmp.push(i);
        i = wrapping_add(tmp.try_get(0).unwrap_or(0), 1);
    }
    i
}"#,
        r#"struct Pair { first: i64, second: i64 }
fn main() -> i64 {
    let mut p = Pair { first: 0, second: 1 };
    loop {
        if p.first == 1000000 { break; }
        p = Pair { first: wrapping_add(p.first, p.second), second: 1 };
    }
    p.first
}"#,
        r#"linear effect Ask { fn ask() -> i64; }
struct Pair { first: i64, second: i64 }
fn main() -> i64 {
    handle Ask in {
        let mut p = Pair { first: 0, second: 1 };
        loop {
            if p.first == 1000000 { break; }
            p = Pair { first: wrapping_add(p.first, Ask::ask()), second: 1 };
        }
        p.first
    } with {
        return x => x,
        ask(k) => k(1),
    }
}"#,
        r#"linear effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    let mut total = 0;
    let mut i = 0;
    loop {
        if i == 1000000 { break; }
        let n = handle Ask in { Ask::ask() } with {
            return x => x,
            ask(k) => k(1),
        };
        total = wrapping_add(total, n);
        i = wrapping_add(i, 1);
    }
    total
}"#,
        r#"fn count(inout i: i64) {
    loop {
        if i == 1000000 { break; }
        let mut xs = ChunkSeq::new[i64]();
        xs.push(i);
        i = wrapping_add(xs.try_get(0).unwrap_or(0), 1);
    }
}
fn main() -> i64 {
    let mut value = 0;
    count(inout value);
    value
}"#,
        r#"copy struct Pair { first: i64, second: i64 }
fn main() -> i64 {
    let mut p = Pair { first: 0, second: 1 };
    for _i in 0..1000 {
        for _j in 0..1000 {
            let old = p;
            p = Pair { first: wrapping_add(p.first, old.second), second: old.second };
            if p.first % 2 == 0 { continue; }
        }
    }
    p.first
}"#,
        r#"fn main() -> i64 {
    let mut n = 0;
    loop {
        if n == 1000000 { break; }
        let (xs, next) = (ChunkSeq::new[i64](), wrapping_add(n, 1));
        n = wrapping_add(next, wrapping_i64(xs.len()));
    }
    n
}"#,
        r#"linear effect Counter { fn next() -> i64; }
struct Pair { a: i64, b: i64 }
fn main() -> i64 {
    handle Counter state s = 0 in {
        let mut p = Pair { a: 0, b: 1 };
        loop {
            if p.a == 1000000 { break; }
            p = Pair { a: wrapping_add(p.a, Counter::next()), b: p.b };
        }
        p.a
    } with {
        return (x, s) => if x == s { s } else { -1 },
        next(s, k) => k(1, wrapping_add(s, 1)),
    }
}"#,
    ] {
        build(source, WASM_TARGET);
        run(&["-W", &memory_limit], "main()", b"", "1000000");
    }

    for source in [
        r#"copy struct Pair { first: i64, second: i64 }
copy enum Cell { Empty, Full(Pair) }
const PAIR: Pair = Pair { first: 41, second: 1 };
const VALUE: Cell = Cell::Full(PAIR);
const UNUSED: Pair = Pair { first: 0, second: 0 };
fn main() -> i64 {
    match VALUE { Cell::Full(p) => p.first +% p.second, Cell::Empty => 0 }
}"#,
        r#"trait Stream[T] { fn next(inout self) -> Option[T]; }
struct Number { value: i64 }
impl Stream[i64] for Number {
    fn next(inout self) -> Option[i64] { Option::Some(self.value) }
}
fn first(inout stream: dyn Stream[i64]) -> i64 {
    for item in inout stream { return item; }
    0
}
fn main() -> i64 {
    let mut n = Number { value: 42 };
    first(inout n)
}"#,
        // The standalone checker declines this borrowed frame in a
        // handler. The package checker must check and lower the loop.
        r#"gen fn items(value: i64) -> u64 eff [Fail[ArithOverflow]] {
    yield 42;
    yield widen_u64(narrow_u8(value));
}
fn main() -> u64 {
    let mut cursor = items(256);
    let mut total: u64 = 0;
    let failed = handle Fail[ArithOverflow] in {
        for n in inout cursor { total = wrapping_add(total, n); }
        false
    } with { return v => v, raise(_, _) => true, };
    if failed { total } else { 0 }
}"#,
        r#"fn id[T](sink x: T) -> T { x }
fn plus_one(x: i64) -> i64 { wrapping_add(x, 1) }
fn main() -> i64 {
    let f = id[fn(i64) -> i64](plus_one);
    f(41)
}"#,
        r#"linear effect Ask { fn ask() -> i64; }
fn get() -> i64 eff [Ask] { Ask::ask() }
fn apply[r: eff](f: fn() -> i64 eff [r]) -> i64 eff [r] { f() }
fn main() -> i64 {
    handle Ask in { apply[eff [Ask]](get) } with {
        return x => x,
        ask(k) => k(42),
    }
}"#,
    ] {
        build(source, WASM_TARGET);
        run(&[], "main()", b"", "42");
    }

    for source in [
        r#"linear effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => wrapping_add(x, 1),
        ask(k) => { let f = |n: i64| k(n); f(41) },
    }
}"#,
        r#"linear effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => wrapping_add(x, 1),
        ask(k) => { let f = || k(41); f() },
    }
}"#,
        r#"linear effect Ask { fn ask() -> i64; }
linear effect Other { fn other() -> i64; }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => wrapping_add(x, 1),
        ask(k) => handle Other in { k(40) } with {
            return x => wrapping_add(x, 1),
            other(j) => j(0),
        },
    }
}"#,
        r#"linear effect Ask { fn ask() -> i64; }
fn apply(sink f: linear fn(sink i64) -> i64) -> i64 { f(41) }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => wrapping_add(x, 1),
        ask(k) => apply(sink k),
    }
}"#,
        r#"linear effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => wrapping_add(x, 1),
        ask(k) => { let resume = k; let again = resume; again(41) },
    }
}"#,
    ] {
        build(source, PREVIEW_3);
        run(RUN_P3, "main()", b"", "42");
        run(RUN_P3, "", b"", "");
    }
    build(
        r#"linear effect Counter { fn next() -> i64; }
fn main() -> i64 {
    handle Counter state s = 0 in {
        wrapping_add(Counter::next(), Counter::next())
    } with {
        return (x, s) => wrapping_add(x, s),
        next(s, k) => { let f = || k(s, wrapping_add(s, 1)); f() },
    }
}"#,
        PREVIEW_3,
    );
    run(RUN_P3, "main()", b"", "3");
    // A second operation suspends while the first clause is still active.
    build(
        r#"linear effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    handle Ask in { let a = Ask::ask(); wrapping_add(a, Ask::ask()) } with {
        return x => wrapping_add(x, 1),
        ask(k) => { let f = || k(41); f() },
    }
}"#,
        PREVIEW_3,
    );
    run(RUN_P3, "main()", b"", "83");
    let alias = std::fs::read_to_string(
        repo().join("tests/fixtures/lockstep/accept_continuation_alias.ves"),
    )
    .unwrap();
    build(&alias, "wasip3");
    run(RUN_P3, "main()", b"", "7");
    std::fs::write(
        dir.join("invalid.ves"),
        r#"linear effect Stdin { fn read_byte() -> u64; }
fn main() -> u64 eff [Stdin] { Stdin::read_byte() }"#,
    )
    .unwrap();
    let bad = compile("invalid.ves", PREVIEW_3);
    assert_ne!(bad.code, 0);
    assert!(
        String::from_utf8_lossy(&bad.stderr)
            .contains("wasm32-wasip3: entry: host capability Stdin")
    );
    std::fs::write(
        dir.join("twice.ves"),
        r#"linear effect Ask { fn ask() -> i64; }
fn main() -> i64 {
    handle Ask in { Ask::ask() } with {
        return x => x,
        ask(k) => { let f = || k(41); wrapping_add(f(), f()) },
    }
}"#,
    )
    .unwrap();
    let twice = compile("twice.ves", PREVIEW_3);
    assert_ne!(twice.code, 0);
    assert!(String::from_utf8_lossy(&twice.stderr).contains("E0303"));

    build(
        r#"linear effect Stdout { fn write(s: String); }
linear effect Clock { fn now_ns() -> u64; }
fn main() -> u64 eff [Stdout,Clock] { Stdout::write("hello"); Clock::now_ns() }"#,
        PREVIEW_3,
    );
    run(RUN_P3, "", b"", "hello");

    for (target, flags) in [(WASM_TARGET, &[][..]), (PREVIEW_3, RUN_P3)] {
        let with_dir = [flags, &["--dir", "."]].concat();
        build(
            r#"linear effect Stdin { fn read_byte() -> i64; }
fn main() -> i64 eff [Stdin] {
    Stdin::read_byte()
}"#,
            target,
        );
        run(flags, "main()", b"\xff", "255");
        run(flags, "main()", b"", "-1");

        let package = dir.join("copy");
        std::fs::create_dir_all(package.join("src")).unwrap();
        std::fs::write(
            package.join("src/main.ves"),
            r#"use @vesper-std/process::{read_wait, stdin_handle};
use @vesper-std/fs::{write_path, read_path, create_dir, remove_dir_all, IoError};
pub fn main() -> u64 eff [Ffi[StdFs], Ffi[StdProcess]] {
    let mut buf = ChunkSeq::new[u8]();
    buf.resize(12, 0);
    let n = match read_wait(stdin_handle(), inout buf.as_slice_mut(), 1000) {
        Result::Ok(x) => wrapping_u64(x),
        Result::Err(_) => return 99,
    };
    handle Fail[IoError] in {
        write_path(in "copy.txt".as_bytes(), in buf[0..n]);
        create_dir(in "temporary");
        create_dir(in "temporary/sub");
        write_path(in "temporary/sub/nested.txt".as_bytes(), in buf[0..n]);
        remove_dir_all(in "temporary");
        read_path(in "copy.txt".as_bytes()).len()
    } with {
        return v => v,
        raise(_, _) => 100,
    }
}"#,
        )
        .unwrap();
        let manifest = |ceiling: &str| {
            let stdlib = repo().join("packages/vesper-std");
            let stdlib = stdlib.to_string_lossy().replace('\\', "/");
            std::fs::write(
                package.join("Loom.toml"),
                format!(
                    r#"[package]
name = "@test/copy"
version = "0.1.0"
edition = "2026"
capability_ceiling = [{ceiling}]

[dependencies]
"@vesper-std/process" = {{ version = "^0.1", path = "{stdlib}/process" }}
"@vesper-std/fs" = {{ version = "^0.1", path = "{stdlib}/fs" }}
"#
                ),
            )
            .unwrap();
        };
        manifest(r#""Fail","Alloc","Ffi[StdProcess]","Ffi[StdFs]""#);
        let copied = compile("copy", target);
        assert_eq!(
            copied.code,
            0,
            "{}",
            String::from_utf8_lossy(&copied.stderr)
        );
        if target == PREVIEW_3 {
            let bytes = std::fs::read(&artifact).unwrap();
            let names = String::from_utf8_lossy(&bytes);
            for import in [
                "wasi:cli/stdin",
                "wasi:filesystem/types",
                "wasi:clocks/monotonic-clock",
            ] {
                assert!(names.contains(&format!("{import}@0.3.0")), "{import}");
            }
            assert!(!names.contains("@0.2."));
        }
        let data = b"hello\0world!";
        run(flags, "main()", data, "100");
        assert!(!dir.join("copy.txt").exists());
        run(&with_dir, "main()", data, "12");
        assert!(!dir.join("temporary").exists());
        assert_eq!(std::fs::read(dir.join("copy.txt")).unwrap(), data);
        run(&with_dir, "main()", b"ab", "2");
        assert_eq!(std::fs::read(dir.join("copy.txt")).unwrap(), b"ab");
        run(&with_dir, "main()", b"", "0");
        std::fs::remove_file(dir.join("copy.txt")).unwrap();
        let before = std::fs::read(&artifact).unwrap();
        manifest(r#""Fail","Alloc","Ffi[StdProcess]""#);
        let denied = compile("copy", target);
        assert_ne!(denied.code, 0);
        assert!(
            String::from_utf8_lossy(&denied.stderr)
                .contains("capability_ceiling: entry requires Ffi[StdFs]")
        );
        assert_eq!(std::fs::read(&artifact).unwrap(), before);
        std::fs::write(
            package.join("src/main.ves"),
            r#"use @vesper-std/process::{read_wait, stdin_handle};
pub fn main(wait: i64) -> i64 eff [Ffi[StdProcess]] {
    let mut buf = ChunkSeq::new[u8]();
    buf.resize(12, 0);
    if wait == 25 {
        // Repeated cancellation must release both ends of the race.
        for _i in 0..4 {
            match read_wait(stdin_handle(), inout buf.as_slice_mut(), wait) {
                Result::Ok(x) => if x != -1 { return -8; },
                Result::Err(_) => return -9,
            }
        }
    }
    if wait == 100 {
        let mut total: i64 = 0;
        loop {
            match read_wait(stdin_handle(), inout buf.as_slice_mut(), wait) {
                Result::Ok(x) => {
                    if x <= 0 { return if x == 0 { total } else { -8 }; }
                    total = wrapping_add(total, x);
                },
                Result::Err(_) => return -9,
            }
        }
    }
    match read_wait(stdin_handle(), inout buf.as_slice_mut(), wait) {
        Result::Ok(x) => x,
        Result::Err(_) => -9,
    }
}"#,
        )
        .unwrap();
        let timed = compile("copy", target);
        assert_eq!(timed.code, 0, "{}", String::from_utf8_lossy(&timed.stderr));
        run(flags, "main(-1)", b"abc", "3");
        run(flags, "main(100)", b"abcdefghijklxyz", "15");
        run(flags, "main(1000)", b"abc", "3");
        run(flags, "main(1000)", b"", "0");
        // A directory opened as stdin reports last-operation-failed. Dropping
        // the error resource is required before the instance can exit cleanly.
        #[cfg(target_os = "linux")]
        {
            let failed = Command::new(runtime)
                .arg("run")
                .args(flags)
                .args(["--invoke", "main(1000)"])
                .arg(&artifact)
                .stdin(std::fs::File::open(dir).unwrap())
                .output()
                .unwrap();
            assert!(failed.status.success());
            assert_eq!(String::from_utf8_lossy(&failed.stdout).trim(), "-9");
        }
        // Keep a pipe open without supplying data. Close it on a deadline so a
        // regression to a blocking read yields EOF instead of hanging the test.
        let mut child = Command::new(runtime)
            .arg("run")
            .args(flags)
            .args(["--invoke", "main(25)"])
            .arg(&artifact)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let writer = child.stdin.take().unwrap();
        let (done, wait) = std::sync::mpsc::channel();
        const PIPE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);
        let guard = std::thread::spawn(move || {
            let _ = wait.recv_timeout(PIPE_DEADLINE);
            drop(writer);
        });
        let output = child.wait_with_output().unwrap();
        let _ = done.send(());
        guard.join().unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "-1");
    }

    // One instance, many calls. Canonical post-return must wait until the
    // host owns every string, then release input, result and guest scratch.
    build(
        "fn main(sink xs: ChunkSeq[String]) -> ChunkSeq[String] { xs }",
        WASM_TARGET,
    );
    const PAYLOAD_BYTES: usize = 2048;
    check_repeated_echo(&artifact, MEMORY_LIMIT_BYTES, PAYLOAD_BYTES);
}

fn check_wide_allocations(core: &[u8]) {
    // Reserve virtual pages without constructing a GiB-sized host value.
    // Touch both ends to catch growth of the wrong memory.
    const PAGE: u32 = 65536;
    const LARGE: u32 = (1 << 30) + PAGE;
    const ALIGNMENT: u32 = 8;
    let engine = wasmtime::Engine::default();
    let module = wasmtime::Module::new(&engine, core).unwrap();
    let mut store = wasmtime::Store::new(&engine, ());
    let instance = wasmtime::Instance::new(&mut store, &module, &[]).unwrap();
    let memory = instance.get_memory(&mut store, "memory").unwrap();
    let realloc = instance
        .get_typed_func::<(u32, u32, u32, u32), u32>(&mut store, "cabi_realloc")
        .unwrap();
    let ptr = realloc.call(&mut store, (0, 0, ALIGNMENT, LARGE)).unwrap();
    let last = ptr.checked_add(LARGE - 1).unwrap();
    for at in [ptr, last] {
        memory.write(&mut store, at as usize, &[42]).unwrap();
    }
    let next = realloc.call(&mut store, (0, 0, ALIGNMENT, PAGE)).unwrap();
    assert_eq!(next, last + 1);
    assert!(
        realloc
            .call(&mut store, (0, 0, ALIGNMENT, u32::MAX))
            .is_err()
    );
}

fn check_repeated_echo(artifact: &Path, limit: usize, payload: usize) {
    let engine = wasmtime::Engine::default();
    let component = wasmtime::component::Component::from_file(&engine, artifact).unwrap();
    let linker = wasmtime::component::Linker::new(&engine);
    let limits = wasmtime::StoreLimitsBuilder::new()
        .memory_size(limit)
        .build();
    let mut store = wasmtime::Store::new(&engine, limits);
    store.limiter(|limits| limits);
    let instance = linker.instantiate(&mut store, &component).unwrap();
    const ENTRY_INTERFACE: &str = "vesper:program/entry@0.1.0";
    let entry = instance
        .get_export_index(&mut store, None, ENTRY_INTERFACE)
        .unwrap();
    let main = instance
        .get_export_index(&mut store, Some(&entry), "main")
        .unwrap();
    let echo = instance
        .get_typed_func::<(Vec<String>,), (Vec<String>,)>(&mut store, main)
        .unwrap();
    const CALLS: usize = 256;
    let input = vec!["λ".to_owned(), String::new(), "x".repeat(payload)];
    for _ in 0..CALLS {
        let (result,) = echo.call(&mut store, (input.clone(),)).unwrap();
        assert_eq!(result, input);
    }
}

#[test]
fn cli_front_answers_as_recorded() {
    if std::env::var_os(goldens::RECORD_ENV).is_some() {
        eprintln!("skipped: recording");
        return;
    }
    with_large_stack(|| {
        let repo = repo();
        let dir = fresh("cli-front");
        let (cli, stage_log) = shared_cli();
        // The CLI outgrew the original front-end reservation. Catch a
        // fallback that retains the entire assembly heap even on a host
        // with enough RAM to finish compiling it.
        if let Some(stages) = stage_log {
            assert!(stages.contains(FRONT_RESET_SUCCESS), "{stages}");
        }
        check_forge_routes(cli, &dir);
        // Reuse the gate's compiler so the test only builds one CLI at a
        // time within its memory reservation.
        if let Some(runtime) = wasmtime_cli_bin() {
            check_components(cli, &fresh("wasm-targets"), &runtime);
        }
        let mut families = Families(BTreeMap::new());
        let mut forge_answered = {
            let mut judge = Judge::new(Some(cli), None, &repo, &dir, &mut families);
            run_helpers(&mut judge);
            judge.answered(FAMILY_FORGE_INPUTS) + judge.answered(FAMILY_FORGE_PROGRAMS)
        };

        let source_count = corpus(&repo).len() * 2;
        let (mut answered, mut declined, mut mismatches) = (0usize, 0usize, 0usize);
        let mut shown = Vec::new();
        let mut by_command: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut vsys_declined = Vec::new();
        let mut valid_declined: Vec<String> = Vec::new();
        let packages = package_dirs(&repo);
        let all_cases = main_cases(&repo, &dir);
        let mut light_indices = Vec::new();
        let mut package_indices = Vec::new();
        for (idx, case) in all_cases.iter().enumerate() {
            let is_package =
                case.family == VSYS_FAMILY || case.args.iter().any(|a| packages.contains(a));
            if is_package {
                package_indices.push(idx);
            } else {
                light_indices.push(idx);
            }
        }
        let light_workers = gate_worker_count(LIGHT_CASE_MIB);
        let package_workers = gate_worker_count(PACKAGE_CASE_MIB);
        let run_case = |case: &Case| {
            let mut argv = vec!["vesper".to_string()];
            argv.extend(case.args.iter().cloned());
            cli.prepared
                .answer(&argv, &case.cwd)
                .unwrap_or_else(|e| panic!("vesper {:?} trapped: {e}", case.args))
        };
        let light_answers = run_parallel(&light_indices, light_workers, |_, &idx| {
            run_case(&all_cases[idx])
        });
        let package_answers = run_parallel(&package_indices, package_workers, |_, &idx| {
            run_case(&all_cases[idx])
        });
        let mut answers: Vec<Option<Answer>> = (0..all_cases.len()).map(|_| None).collect();
        for (idx, ans) in light_indices.into_iter().zip(light_answers) {
            answers[idx] = Some(ans);
        }
        for (idx, ans) in package_indices.into_iter().zip(package_answers) {
            answers[idx] = Some(ans);
        }
        for (Case { cwd, args, family }, ours) in all_cases.into_iter().zip(answers) {
            let ours = ours.expect("every case completed");
            let row = by_command.entry(family.clone()).or_default();
            let key = args.join(" ");
            let goldens = families.of(&family);
            if is_decline(&ours, &args) {
                let command = args.first().map(String::as_str);
                assert_ne!(command, Some("forge"), "declined {key}");
                assert_ne!(
                    command,
                    Some(DOC_COMMAND),
                    "Stage 2 declined a documentation case: {key}"
                );
                declined += 1;
                row.1 += 1;
                if let Some(source) = plain_check_source(&args)
                    && cwd == repo
                    && goldens.row(&key).is_some_and(|r| r.code == 0)
                {
                    valid_declined.push(source.to_string());
                }
                goldens.declined(&key);
                if VSYS_PACKAGES.iter().any(|p| args.iter().any(|a| a == *p)) {
                    vsys_declined.push(args.join(" "));
                }
                continue;
            }
            answered += 1;
            if args.first().is_some_and(|command| command == "forge") {
                forge_answered += 1;
            }
            row.0 += 1;
            let tie = args.iter().any(|a| a == "hir")
                && !args.iter().any(|a| a == "--no-ast-opt")
                && OPTIMIZE_EQUAL_COST_TIES
                    .iter()
                    .any(|t| args.iter().any(|a| a == t));
            // A tie may differ in the HIR on stdout only.
            let compare = if tie {
                goldens::Compare::StatusAndStderr
            } else {
                goldens::Compare::Whole
            };
            if let Some(report) = goldens.expect_as(&key, &ours, compare) {
                mismatches += 1;
                if shown.len() < MAX_SHOWN {
                    shown.push(format!("vesper {report}\n=== ours\n{}", show(&ours)));
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        for (command, (yes, no)) in &by_command {
            eprintln!("{command}: {yes} answered, {no} declined");
        }
        eprintln!(
            "{answered} answered ({mismatches} differ), {declined} declined, over {source_count} sources",
        );
        assert!(
            mismatches == 0,
            "{mismatches} answers differ from the recorded ones:\n{}",
            shown.join("\n")
        );
        for goldens in families.0.values_mut() {
            goldens.finish();
        }
        const MIN_RECORDED_FORGE: usize = 6_101;
        assert!(
            forge_answered >= MIN_RECORDED_FORGE,
            "only {forge_answered} recorded Forge comparisons"
        );
        eprintln!("recorded Forge comparisons: {forge_answered} answered");
        assert!(
            vsys_declined.is_empty(),
            "the Rust-free check declined packages with .vsys libraries: {vsys_declined:?}"
        );
        assert_eq!(
            valid_declined, CHECK_VALID_DECLINES,
            "the valid programs the Rust-free `check` declines changed: a valid program must \
             never decline, and a source that no longer declines leaves CHECK_VALID_DECLINES"
        );
        assert!(
            answered >= MIN_ANSWERED,
            "{answered} cases answered, fewer than {MIN_ANSWERED}"
        );
    });
}

/// Records the Rust compiler's answers to every case of the main loop and of
/// the helper checks, answered or declined by `vesper`:
/// `VESPER_GOLDEN_RECORD=<its vesper>` and `VESPER_GOLDEN_PROVENANCE`. Runs
/// every case a second time in another scratch directory and requires the same
/// answers, so no recorded answer holds a path or a time. Does nothing without
/// the variable.
#[test]
fn record_cli_front_goldens() {
    let Some(exe) = std::env::var_os(goldens::RECORD_ENV).map(PathBuf::from) else {
        eprintln!("skipped: set {} to record", goldens::RECORD_ENV);
        return;
    };
    let exe = std::path::absolute(&exe).unwrap();
    let repo = repo();
    let mut families = Families(BTreeMap::new());
    for round in 0..2 {
        let dir = fresh("cli-front-record");
        {
            let mut judge = Judge::new(None, Some(&exe), &repo, &dir, &mut families);
            judge.repeat = round == 1;
            run_helpers(&mut judge);
        }
        for Case { cwd, args, family } in main_cases(&repo, &dir) {
            let answer = reference(&exe, &args, &cwd);
            let key = args.join(" ");
            let goldens = families.of(&family);
            if round == 0 {
                goldens.record(&key, &answer);
            } else if let Some(report) = goldens.expect(&key, &answer) {
                panic!("the answer is not repeatable: {report}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    for goldens in families.0.values_mut() {
        goldens.finish();
    }
}

/// The valid corpus sources (the reference compiler's `check` exits 0) whose
/// `check` `vesper` still declines. A valid program must never decline: the
/// list only shrinks, and the test fails both when a source joins it and when
/// one leaves it without being removed.
const CHECK_VALID_DECLINES: &[&str] = &[];

/// The `lean_extract` fixtures with generators that `emit --emit lean` answers
/// in `vesper`: each answer is a Lean module.
const LEAN_GENERATOR_ANSWERS: &[&str] = &[
    "failing_generator",
    "generator_captured_callback",
    "generator_division",
    "generator_effect_row",
    "generator_integer_casts",
    "generator_labeled_row",
    "generator_narrowing",
    "generator_negation",
    "generator_open_row",
    "generator_overflow",
    "generator_residual_callback",
    "generator_residual_helper",
    "generator_saturating_casts",
    "generator_try",
    "linear_generator",
    "owned_effect_branch",
    "owned_effect_nested",
    "owned_effect_trace",
];

/// The `bounded_generics` fixtures whose generators are created and polled
/// under different handlers: the answer keeps each instance under the
/// capability it was created with, so the Lean module evaluates to 42.
const LEAN_SCOPED_GENERATOR_ANSWERS: &[&str] = &[
    "generator_scoped_pair",
    "generator_scoped_rows",
    "generator_scoped_shadow",
];

/// The answers whose generator takes an effectful callback: the module models
/// it first-order, as a code enum the frame holds and an invoke effect the
/// polls interpret.
const LEAN_CALLBACK_ANSWERS: &[&str] =
    &["generator_captured_callback", "generator_residual_callback"];

/// What marks that first-order model in the Lean the extraction writes.
const LEAN_CALLBACK_MODEL: &str = "Effect_Generator_Invoke_readings";

/// The fixtures with generators it still declines: none since the linear
/// generator's by-value `for` checks.
const LEAN_GENERATOR_DECLINES: &[&str] = &[];

/// Valid variants of the callback fixtures that the first-order model does not
/// cover (label, fixture, text to replace, replacement): a callback held in a
/// local, and a closure that writes a captured local.
const LEAN_CALLBACK_DECLINED_VARIANTS: &[(&str, &str, &str, &str)] = &[
    (
        "callback-in-a-local",
        "generator_residual_callback",
        "let mut cursor = readings[eff [Offset]](supplied);",
        "let cb: copy fn() -> i64 eff [Offset] = supplied; let mut cursor = readings[eff [Offset]](cb);",
    ),
    (
        "closure-writes-a-capture",
        "generator_captured_callback",
        "wrapping_add(Offset::offset(), wrapping_sub(delta, adjustment))",
        "{ delta = wrapping_add(delta, 1); wrapping_add(Offset::offset(), wrapping_sub(delta, adjustment)) }",
    ),
];

/// The first line of every Lean module the extraction writes.
const LEAN_MODULE_HEAD: &str = "import «Std»";

// Time `vesper forge` against the reference executable named by
// VESPER_FORGE_BENCH_REFERENCE, if set. The reference pays process startup and
// Stage 2 pays component instantiation. Neither timing includes compilation.
fn measure_forge_cli(cli: &Compiler) {
    const EPOCHS: usize = 12;
    const INPUTS: [&str; 4] = [
        "tests/fixtures/source_macros/keep.ves",
        "tests/fixtures/source_macros/implicit_overflow.ves",
        "tests/fixtures/source_macro_tuples/linear_consume.ves",
        "tests/fixtures/source_macro_parameters/linear_consume.ves",
    ];
    let Some(exe) = std::env::var_os("VESPER_FORGE_BENCH_REFERENCE") else {
        return;
    };
    let repo = repo();
    let cases: Vec<_> = INPUTS
        .into_iter()
        .flat_map(|file| {
            FORGE_ACTIONS.map(|action| ["vesper", "forge", action, file].map(String::from))
        })
        .collect();
    let rust = |args: &[String]| reference(Path::new(&exe), &args[1..], &repo);
    let vesper = |args: &[String]| cli.prepared.answer(args, &repo).unwrap();
    for args in &cases {
        assert_eq!(vesper(args), rust(args), "{args:?}");
    }
    let time = |run: &dyn Fn(&[String]) -> Answer| {
        let start = std::time::Instant::now();
        for args in &cases {
            std::hint::black_box(run(args));
        }
        start.elapsed().as_nanos()
    };
    let mut pairs = String::new();
    for _ in 0..EPOCHS {
        let (a, b, c, d) = (time(&rust), time(&vesper), time(&vesper), time(&rust));
        pairs += &format!(" {}:{}", a + d, b + c);
    }
    println!("flip-gate pairs forge-cli{pairs}");
}

// These execution and verification tests exercise the Stage 2 pipeline
// directly. Only the Forge commands below have a reference CLI oracle.
fn check_catalog_routes(cli: &Compiler, dir: &Path) {
    const INPUT: &str = "catalog.ves";
    let run = |command: &str, source: &str, flags: &[&str]| {
        std::fs::write(dir.join(INPUT), source).unwrap();
        let mut argv = vec!["vesper".into(), command.into(), INPUT.into()];
        argv.extend(flags.iter().map(|s| s.to_string()));
        cli.prepared.answer(&argv, dir).unwrap()
    };
    const OUT: &str = "copy struct Pair { a: u64, b: u64 }
        fn init(out dst: Pair) { dst.a = 20; dst.b = 22; }
        fn main() -> u64 { let mut p: Pair = uninit; init(out p); wrapping_add(p.a, p.b) }";
    let initialized = OUT.replace("p: Pair = uninit", "p = Pair { a: 0, b: 0 }");
    let overwrite = run("check", &initialized, &["--json"]);
    assert_ne!(overwrite.code, 0, "{}", show(&overwrite));
    assert!(
        String::from_utf8_lossy(&overwrite.stdout).contains("E1595"),
        "{}",
        show(&overwrite)
    );
    let filled = run("run", OUT, &[]);
    assert_eq!(filled.code, 0);
    assert_eq!(filled.stdout, b"42\n");
    for source in [
        "fn main() -> u64 { let uninit = 42u64; let x = uninit; x }",
        "fn get(uninit:u64)->u64 {let mut x:u64=uninit;x} fn main()->u64 {get(42)}",
        "fn main()->u64 {let (uninit,b)=(40u64,2u64);{let x=uninit;wrapping_add(x,b)}}",
        "fn put(out x:u64){x=42;} fn main()->u64 {let mut x:u64=uninit;put(out x);x}",
        "copy struct Pair {a:u64,b:u64} copy struct Packet{p:Pair} fn put(out x:Pair){x.a=19;x.b=23;} fn main()->u64 {let mut x:Packet=uninit;put(out x.p);wrapping_add(x.p.a,x.p.b)}",
        "struct Packet {a:u64,b:u64} fn put(out x:Packet){x.a=19;x.b=23;} fn main()->u64 {let mut x:Packet=uninit;put(out x);wrapping_add(x.a,x.b)}",
        "linear struct Packet {a:u64,b:u64} fn put(out x:Packet){x.a=19;x.b=23;} fn main()->u64 {let mut x:Packet=uninit;put(out x);let Packet{a,b}=x;wrapping_add(a,b)}",
        "fn put[T](out x:T,sink value:T){x=value;} fn main()->u64 {let mut x:u64=uninit;put(out x,42u64);x}",
        "fn build(b:bool)->u64 {let mut x:u64=uninit; if b {x=42;} else {x=0;} x} fn main()->u64 {build(true)}",
    ] {
        let checked = run("check", source, &["--json"]);
        assert_eq!(checked.code, 0, "{source}: {}", show(&checked));
        let output = run("run", source, &[]);
        assert_eq!(output.code, 0, "{source}: {}", show(&output));
        assert_eq!(output.stdout, b"42\n", "{source}");
    }
    // Normal returns own all leaves. Aborts cannot abandon a linear
    // record, even one whose representation is entirely copyable.
    for (source, diagnostic) in [
        (
            "copy struct Pair{a:i64,b:i64} fn put(out x:Pair,c:bool) eff [Fail[i64]] {x.a=1;if c{Fail::raise(2)} x.b=4;}",
            "",
        ),
        (
            "copy struct Pair{a:i64,b:i64} fn put(out x:Pair,c:bool) eff [Fail[i64]] {x.a=1;if c{Fail::raise(2)} else {x.b=4;}}",
            "",
        ),
        (
            "linear struct Token{n:i64} fn put(out x:Token,c:bool) eff [Fail[i64]] {x=Token{n:1};if c{Fail::raise(2)}}",
            "E0402",
        ),
        (
            "linear struct Token{n:i64} fn put(out x:Token,c:bool) eff [Fail[i64]] {if c{Fail::raise(2)} x=Token{n:1};}",
            "",
        ),
        ("fn put(out x:i64) eff [Fail[i64]] {Fail::raise(2)}", ""),
        ("fn put(out x:i64) {return {x=1;};}", ""),
        ("fn put(out x:i64) {if {x=1;true} {return;} }", ""),
        ("fn put(out x:i64){x=1;let x=2;}", "E1595"),
        ("fn put(out x:i64){let x=2;}", "E1595"),
        ("fn put(out x:i64){x=1;{let x=2; x;}}", "E1595"),
        (
            "linear struct Token{n:i64} fn fill(out x:Token,c:bool) eff [Fail[i64]] {if c {Fail::raise(2)} x=Token{n:1};} fn wrap(out y:Token) eff [Fail[i64]] {fill(out y,false);}",
            "",
        ),
    ] {
        let checked = run("check", source, &["--json"]);
        assert_eq!(
            checked.code,
            u64::from(!diagnostic.is_empty()),
            "{source}: {}",
            show(&checked)
        );
        if diagnostic.is_empty() {
            assert_eq!(checked.stdout, b"[]\n");
        } else {
            assert!(
                String::from_utf8_lossy(&checked.stdout).contains(diagnostic),
                "{source}: {}",
                show(&checked)
            );
        }
    }
    let duplicate = run("check", "fn init(out x:u64) {x=1; x=2;}", &["--json"]);
    assert_eq!(duplicate.code, 1);
    assert!(String::from_utf8_lossy(&duplicate.stdout).contains("E1595"));

    const LEAN: &[&str] = &["--emit", "lean"];
    const PROOF: &str = "use @vesper-std/verify::{Int,ghost_calc};
        @proof fn chain(x:Int) {ghost calc {x*x == x*x+0; <= x*x+1 }}
        fn keep(x:bool)->bool ensures result==x {x}";
    const LOOP: &str = "use @vesper-std/verify::while_verified;
        fn down(n:u8)->u8 {let mut i=n;while i>0 invariant i<=n decreases i {i=wrapping_sub(i,1);};i}";
    for (src, expected) in [
        (PROOF, &["  calc\n", "by grind"][..]),
        (LOOP, &["-- invariant", "-- decreases", "bv_decide"][..]),
    ] {
        let output = run("emit", src, LEAN);
        assert_eq!(
            output.code,
            0,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8(output.stdout).unwrap();
        for part in expected {
            assert!(text.contains(part), "missing {part} in Lean for {src}");
        }
    }
    for src in [
        PROOF.replace("x*x+1", "0"),
        LOOP.replace("wrapping_sub(i,1)", "i"),
    ] {
        let output = run("emit", &src, LEAN);
        assert_eq!(output.code, 1);
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("verification failed"));
    }
}

// Exercise the manifest file and mixed syntax in addition to the recorded
// invocation corpus. Every Forge route must answer in both suites.
fn check_forge_routes(cli: &Compiler, dir: &Path) {
    check_catalog_routes(cli, dir);
    measure_forge_cli(cli);
    const SOURCE: &str = r#"sugar twice: call { rule (twice!($x:expr_syntax)) => { wrapping_add($x, $x) } }
macro keep($x:expr) -> expr { quote { $x } }
fn main() -> u64 { keep!(twice!(21)) }
"#;
    const INPUT: &str = "mixed.ves";
    const MANIFEST: &str = "manifest.json";
    // Recorded with the Rust frontend on SOURCE, including its final LF.
    const MODULE_DIGEST: &str = "946994c510930b2bc0d216940fc21db1ed95222208f4b70a41a0f6373420fff1";
    std::fs::write(dir.join(INPUT), SOURCE).unwrap();
    let run = |action: &str, flags: &[&str]| {
        let mut argv = vec!["vesper".into(), "forge".into(), action.into(), INPUT.into()];
        argv.extend(flags.iter().map(|s| s.to_string()));
        cli.prepared.answer(&argv, dir).unwrap()
    };
    let success = |answer: Answer| {
        assert_eq!(answer.code, 0, "{}", show(&answer));
        assert!(answer.stderr.is_empty(), "{}", show(&answer));
        String::from_utf8(answer.stdout).unwrap()
    };
    // Subtracting an oversized argument from the limit must not wrap.
    const OVER_ARGUMENT_LIMIT: usize = 16 * 1024 + 1;
    let excessive = "x".repeat(OVER_ARGUMENT_LIMIT);
    let rejected = run("check", &["--package", &excessive]);
    assert_eq!(rejected.code, 1);
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("source macro argument budget exceeded")
    );
    assert!(String::from_utf8_lossy(&rejected.stdout).contains("\"stage\":\"config\""));
    let check = success(run("check", &[]));
    assert!(check.contains(MODULE_DIGEST), "{check}");
    let expanded = success(run("expand", &[]));
    assert_eq!(expanded.trim(), "fn main() -> u64 { wrapping_add(21, 21) }");
    let migrated = success(run("migrate", &[]));
    assert!(migrated.starts_with("sugar twice:"));
    assert!(migrated.contains("sugar keep: call"));
    assert!(migrated.contains("keep!(twice!(21))"));
    let flags = ["--provenance", MANIFEST];
    let lean = success(run("lean", &flags));
    assert!(lean.contains("«main$macro_provenance»"));
    assert!(lean.contains("«vesper$macro_provenance»"));
    assert!(lean.contains(MODULE_DIGEST));
    let manifest = std::fs::read_to_string(dir.join(MANIFEST)).unwrap();
    assert!(manifest.ends_with(&format!("  \"digest\": \"{MODULE_DIGEST}\"\n}}\n")));
    std::fs::write(dir.join(MANIFEST), "existing").unwrap();
    let refused = run("lean", &flags);
    assert_ne!(refused.code, 0);
    assert!(refused.stdout.is_empty());
    assert_eq!(
        std::fs::read_to_string(dir.join(MANIFEST)).unwrap(),
        "existing"
    );

    // Grouping an expression does not introduce its effects. Keep the
    // caller attribution across a second, hygienic macro expansion.
    const FORWARD: &str = r#"sugar wrap: call { rule (wrap!($x:expr_syntax)) => { $x } }
fn bump(in x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }
macro keep($x:expr) -> expr { quote { $x } }
fn main() -> u64 eff [Fail[ArithOverflow]] { keep!(wrap!(bump(41))) }
"#;
    std::fs::write(dir.join(INPUT), FORWARD).unwrap();
    for action in FORGE_ACTIONS {
        let output = success(run(action, &[]));
        if action == "expand" {
            assert!(output.contains("{ bump(41) }"));
        }
    }
    const COPY: &str = "sugar wrap: call { rule (wrap!($x:expr_syntax)) => { $x } } copy struct P {a:u64} macro keep($x:expr) -> expr { quote { $x } } fn read(p:P)->P {keep!(wrap!(p))}";
    std::fs::write(dir.join(INPUT), COPY).unwrap();
    assert!(
        success(run("check", &[])).contains("fn read(__forge_local_0:P)->P { __forge_local_0 }")
    );

    // A typed marker on a generated argument must not tell the caller
    // to upgrade a borrowed capture. Exercise direct and nested effects,
    // including a quotation whose own policy is stricter than the sugar.
    const WRAPPED: &str = "effect Log { fn event(); } fn log() eff [Log] { Log::event(); } macro leaky() -> expr { quote { log() } } sugar wrapped: expr { rule (wrapped {}) => { leaky!() } } fn main() eff [Log] { wrapped {} }";
    const TUPLE_ARITY: usize = 7_000;
    let wide_quote = format!(
        "macro make()->expr{{quote{{({})}}}} fn main(){{make!()}}",
        vec!["0"; TUPLE_ARITY].join(",")
    );
    let extra = [
        (
            String::from(
                "fn change(inout n:i64){n=1;} sugar alter:expr {rule(alter $p:place $b:block)=>{change($p)}} fn main(){let mut n=0;alter n {} }",
            ),
            "E0143",
        ),
        (
            String::from(
                "sugar clear_seq:expr {rule(clear_seq $p:place $b:block)=>{$p.clear()}} fn main(){let mut xs = ChunkSeq::new[i64](); clear_seq xs {}}",
            ),
            "E0143",
        ),
        (
            String::from(
                "struct P {value:u64} fn eat(sink p:P){} sugar consume:expr {rule(consume $p:place $b:block)=>{eat($p)}} fn main(){let a=P{value:0};consume a {} }",
            ),
            "E0143",
        ),
        (WRAPPED.to_owned(), "E0144"),
        (WRAPPED.replace("leaky!()", "Log::event()"), "E0144"),
        (
            WRAPPED.replace("quote { log() }", "quote { Log::event() }"),
            "E0144",
        ),
        (
            String::from(
                "fn bump(in x:u64)->u64 eff [Fail[ArithOverflow]] { x + 1 } sugar nxt:expr {rule(nxt {})=>{bump(41)}} fn main()->u64 eff [Fail[ArithOverflow]]{nxt {}}",
            ),
            "E0144",
        ),
        (
            WRAPPED.replace("wrapped: expr", "wrapped: expr emits eff [Log]"),
            r#""stage":"authority""#,
        ),
        (wide_quote, r#""stage":"resource""#),
    ];
    let reference_exe = std::env::var_os("VESPER_FORGE_BENCH_REFERENCE");
    let mut compared = 0usize;
    for (source, reason) in extra {
        std::fs::write(dir.join(INPUT), format!("{source}\n")).unwrap();
        for action in FORGE_ACTIONS {
            let result = run(action, &[]);
            if action == "check" {
                assert_eq!(result.code, 1, "{}", show(&result));
                assert!(
                    String::from_utf8_lossy(&result.stdout).contains(reason),
                    "{}",
                    show(&result)
                );
            }
            if let Some(exe) = &reference_exe {
                let args = ["forge", action, INPUT].map(String::from);
                let expected = reference(Path::new(exe), &args, dir);
                assert_eq!(result, expected, "{action} {reason}");
                compared += 1;
            }
        }
    }

    // Compare acceptance, diagnostic precedence and the exact stream on
    // either side of the inferred-type and lexical-scope budgets.
    let mut probes = vec![
        String::from("fn f(){let a=||42; a();}"),
        String::from("fn f()->i64{let a=||42; a()}"),
        String::from("fn f()->i64{let a=|x:i64|x;a(42)}"),
        String::from("use @a/b::f; fn g() {}"),
        String::from("fn f()->i64 {let a=g; a()} fn g()->i64{42}"),
        String::from("fn f()->i64 {let a=g; 42} fn g()->i64{42}"),
        String::from("fn f()->i64 {let a=g; a(42)} fn g(x:i64)->i64{x}"),
        String::from("struct S { x: fn()->u64 } fn f() {}"),
        String::from("fn f()->i64{(1,2).0}"),
        String::from("fn f()->i64{((((((((((((((((((((((((((((42))))))))))))))))))))))))))))}"),
        String::from(
            "fn f(){ let xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx=1; }",
        ),
        String::from("struct X{f:fn()->i64} fn g(in x:X){}"),
        String::from("fn f()->i64{let a:fn()->i64=||42; a()}"),
        String::from("fn f(){let a=||();}"),
        String::from("fn f()->i64{let a: copy fn()->i64=||42; a()}"),
    ];
    // Multiple effects at the same expansion site are deduplicated
    // independently, in declaration order. Separate sites remain separate.
    probes.extend([
        String::from("effect A {fn a();} effect B {fn b();} fn g()->i64 eff [A,B]{42} macro m()->expr{quote{g()}} fn f()->i64 eff [A,B]{m!()}"),
        String::from("effect A {fn a();} effect B {fn b();} fn g()->i64 eff [B,A]{42} macro m()->expr{quote{g()}} fn f()->i64 eff [B,A]{m!()}"),
        String::from("effect A {fn a();} effect B {fn b();} fn g()->i64 eff [A]{42} fn h()->i64 eff [B]{42} macro m()->expr{quote{wrapping_add(g(),h())}} fn f()->i64 eff [A,B]{m!()}"),
        String::from("effect A {fn a();} effect B {fn b();} fn g()->i64 eff [A]{42} macro m()->expr{quote{wrapping_add(g(),g())}} fn f()->i64 eff [A]{m!()}"),
        String::from("effect A {fn a();} effect B {fn b();} fn g()->i64 eff [A,B]{42} macro m()->expr{quote{wrapping_add(g(),g())}} fn f()->i64 eff [A,B]{m!()}"),
        String::from("effect A {fn a();} effect B {fn b();} fn g()->i64 eff [A]{42} macro m()->expr{quote{g()}} fn f()->i64 eff [A]{wrapping_add(m!(),m!())}"),
    ]);
    // Surface spelling must not change which resolved types are accepted
    // or drop the original parameter names from the signed headers.
    for declaration in [
        "fn f(in p.{x}: P)->i64{p.x}\nstruct P{x:i64,y:i64}",
        "fn f(inout p.{x}: P){p.x=42;}\nstruct P{x:i64,y:i64}",
        "fn f(n:i64,)->i64{n}",
        "fn f(n:i64)->i64 eff [] {n}",
        "fn f(n:i64)->i64 eff [e:Log] {n} effect Log{fn note();}",
        "fn f(n:i64)->i64 eff [Log,] {n} effect Log{fn note();}",
        "fn f(n:i64)->i64 eff [Log[(i64,)]] {n} effect Log[T]{fn note(x:T);}",
        "fn f()->Option[i64]{Option::Some(42)}",
        "fn f()->Option[i64]{Option::None}",
        "fn f()->Result[i64,i64]{Result::Ok(42)}",
        "fn f()->Result[i64,i64]{Result::Err(10)}",
        "fn f(x:i64)->i64{let a:fn(i64)->i64=g; a(x)} fn g(x:i64)->i64{x}",
        "fn f(){let a=Some(1);}",
        "fn f(x:i64)->i64{let a:i64=x; a}",
        "struct Wrap{f:fn()->i64}",
        "struct X{f:fn(i64)->i64 eff [Log]} effect Log {fn note();}",
        "effect Use {fn receive(f: fn(i64)->i64);}",
        "@fip fn f(x:i64)->i64{x}",
        "fn f(x:i64)->i64{let g=x; g}",
        "fn f(x:Option[Option[Option[Option[Option[Option[Option[Option[Option[Option[i64]]]]]]]]]]){}",
        "fn f(x:i64)->i64{let a=wrapping_add(x,2); a}",
        "fn f(){{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{0;}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}",
    ] {
        probes.push(format!(
            "{declaration}\nmacro keep($x:expr)->expr{{quote{{$x}}}}\nfn main()->i64{{keep!(42)}}\n"
        ));
    }
    // Binding takes precedence over expansion errors, including when
    // the module contains non-function support declarations.
    for header in [
        "struct X{x:i64}",
        "enum A{X,Y}",
        "effect Log {fn tell(n:i64);}",
        "use foo::bar;",
        "use @foo/lib::sub::bar;",
        "trait Echo {fn f(self)->i64;}",
        "struct T{} impl T{fn get(self)->i64{42}}",
        "const VAL:i64=42;",
        "type Byte = u8;",
        "extern fn helper(x:i64)->i64;",
        "fn f(x:i64)->i64{x}",
        "fn f(x:i64)->i64{x} fn f(x:i64)->i64{x}",
        "pub fn helper(x:i64)->i64{x}",
        "use @vesper-std/core::mem::emplace;",
        "test {fn ok()->bool{true}}",
    ] {
        for body in ["$x", "missing($x)", "let"] {
            probes.push(format!("{header}\nmacro m($x: expr) -> expr {{ quote {{ {body} }} }}\nfn main()->i64 {{m!(42)}}\n"));
        }
    }
    for count in [50, 75, 120, 160, 170, 200, 250, 257, 320] {
        probes.push(
            (0..count)
                .map(|i| format!("fn f{i}()->i64{{{i}}}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    for count in [100, 180, 330, 500, 516, 600] {
        probes.push(format!("fn f(){{{}}}", "0;".repeat(count)));
    }
    for count in [40, 70, 120, 180, 220, 250] {
        let body: String = (0..count).map(|i| format!("let var{i}={i};")).collect();
        probes.push(format!("fn f(){{{body}}}"));
    }
    for count in [1, 5, 9, 18, 38, 64, 80] {
        const LONG_PREFIX_BYTES: usize = 105;
        let prefix = "z".repeat(LONG_PREFIX_BYTES);
        let body: String = (0..count).map(|i| format!("let {prefix}{i}=1;")).collect();
        probes.push(format!("fn f(){{{body}}}"));
    }
    for count in [12, 22, 36, 52, 70, 95, 110, 120, 150, 215, 240, 250] {
        probes.push(format!("fn f(){{ ({});}}", vec!["0"; count].join(",")));
    }
    for (values, arities) in [("0", 80..=108), ("0u8", 63..=76)] {
        for count in arities {
            probes.push(format!("fn f(){{({});}}", vec![values; count].join(",")));
        }
    }
    for permit in ["Use[A]", "Use[B]", "Use", ""] {
        for call in ["Use::touch(in $v)", "touch(in $v)", "touch_a(in $v)"] {
            let row = if permit.is_empty() {
                String::new()
            } else {
                format!("emits eff [{permit}]")
            };
            let helper = if call.starts_with("touch(") {
                "fn touch[T:mod copy](in x:T) eff[Use[T]]{Use::touch(in x);}"
            } else {
                ""
            };
            probes.push(format!("copy struct A{{}} copy struct B{{}} effect Use[T:mod copy]{{fn touch(in x:T);}} {helper} fn touch_a(in x:A) eff[Use[A]]{{Use::touch(in x);}} sugar apply:expr {row} {{rule(apply $v:expr_syntax $b:block)=>{{{call}}}}} fn f(in x:A) eff[Use[A]]{{apply x {{}}}}"));
        }
    }
    // Exercise lexical resolution through handler clauses and a sugar
    // expansion embedded in a legacy macro source. The reference decides
    // the exact rejection stage, including for unsupported handlers.
    for name in ["check", "answer", "helper", "resume"] {
        for body in ["42", "local", "helper()", "Read::answer()"] {
            probes.push(format!("linear effect Read {{fn answer()->i64;}} fn helper()->i64{{42}} fn f()->i64 {{let local=42;handle Read in {{{body}}} with {{return v=>v,{name}(k)=>k(local),}}}}"));
            probes.push(format!("fn helper()->i64{{42}} macro get()->expr{{quote{{helper()}}}} sugar wrap:expr {{rule(wrap $b:block)=>{{{{let {name}=1; $b}}}}}} fn f()->i64{{let local=get!();wrap {{{body}}}}}"));
        }
    }
    for source in probes {
        std::fs::write(dir.join(INPUT), &source).unwrap();
        for action in FORGE_ACTIONS {
            let result = run(action, &[]);
            assert!(
                matches!(result.code, 0 | 1),
                "{action} {source}: {}",
                show(&result)
            );
            let args = ["forge", action, INPUT].map(String::from);
            assert!(!is_decline(&result, &args), "{action} declined {source}");
            if let Some(exe) = &reference_exe {
                let expected = reference(Path::new(exe), &args, dir);
                assert_eq!(result, expected, "{action} {source}");
                compared += 1;
            }
        }
    }

    if reference_exe.is_some() {
        eprintln!("additional Forge comparisons: {compared} answered");
    }
    // The last effect and the first must have independent grants even
    // when the graph spans multiple machine words. This digest comes
    // from the Rust frontend with the E66 grant.
    const EFFECT_PREFIX: usize = 66;
    const WIDE_DIGEST: &str = "b84568f6c2d5c4dfa2e3b37924c51bdbf337197b299d4e60cd574d7e2950b7c2";
    const WIDE_POLICY: &str = "wide-policy.json";
    let mut wide = (0..EFFECT_PREFIX)
        .map(|i| format!("effect E{i} {{}}\n"))
        .collect::<String>();
    wide.push_str("effect E66 { fn go() -> u64; }\nmacro run()->expr {quote{E66::go()}}\nfn read()->u64 eff [E66]{run!()}\n");
    std::fs::write(dir.join(INPUT), wide).unwrap();
    let with_grant = |name: &str| {
        let policy = format!(
            r#"{{"schema":"vesper.forge.policy/1","macro_emits":[{{"name":"run","effects":["{name}"]}}],"caller_ceiling":["{name}"]}}"#
        );
        std::fs::write(dir.join(WIDE_POLICY), policy).unwrap();
        run("check", &["--policy", WIDE_POLICY])
    };
    assert!(success(with_grant("E66")).contains(WIDE_DIGEST));
    let denied = with_grant("E0");
    assert_eq!(denied.code, 1);
    assert!(String::from_utf8_lossy(&denied.stdout).contains("requires pkg1::E66"));
    const COMMENT_BYTES: usize = 9 * 1024;
    let padded = format!(
        "//{}\nfn main() -> u64 {{ 42 }}\n",
        "x".repeat(COMMENT_BYTES)
    );
    std::fs::write(dir.join(INPUT), &padded).unwrap();
    assert_eq!(success(run("expand", &[])), padded);
    const BAD_FUNCTIONS: usize = 20;
    let errors: String = (0..BAD_FUNCTIONS)
        .map(|i| format!("fn f{i}() -> bool {{ 0 }}\n"))
        .collect();
    std::fs::write(dir.join(INPUT), errors).unwrap();
    let bad = run("check", &[]);
    assert_ne!(bad.code, 0);
    assert!(
        String::from_utf8_lossy(&bad.stdout).contains("semantic check failed (40 diagnostics)"),
        "{}",
        show(&bad)
    );

    const POLICY: &str = "grant.json";
    const CHECKED_CALL: &str = r#"fn bump(in x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }
macro next() -> expr { quote { bump(41) } }
fn main() -> u64 eff [Fail[ArithOverflow]] { next!() }
"#;
    std::fs::write(dir.join(INPUT), CHECKED_CALL).unwrap();
    let flags = ["--policy", POLICY, "--package", "@example/check"];
    for (emits, ceiling, denial) in [
        ("[]", "[]", "denied by emits"),
        (r#"["Fail"]"#, "[]", "denied by ceiling"),
        ("[]", r#"["Fail"]"#, "denied by emits"),
        (r#"["Fail"]"#, r#"["Fail"]"#, ""),
    ] {
        let policy = format!(
            r#"{{"schema":"vesper.forge.policy/1","macro_emits":[{{"name":"next","effects":{emits}}}],"caller_ceiling":{ceiling}}}"#
        );
        std::fs::write(dir.join(POLICY), policy).unwrap();
        let answer = run("check", &flags);
        if denial.is_empty() {
            let report = success(answer);
            assert!(report.contains(r#""package":"@example/check""#));
            assert!(report.contains(r#""requirements":[{"effect":{"package":0,"name":"Fail"}"#));
        } else {
            assert_ne!(answer.code, 0);
            assert!(
                String::from_utf8_lossy(&answer.stderr).contains(denial),
                "{}",
                show(&answer)
            );
        }
    }
}

#[test]
fn cli_emit_lean_answers_generator_fixtures() {
    with_large_stack(|| {
        let repo = repo();
        let dir = fresh("cli-lean-generators");
        let (cli, _) = shared_cli();
        enum LeanKind {
            Scoped,
            Generator(&'static str),
            Decline,
        }
        let mut jobs: Vec<(String, String, LeanKind)> = Vec::new();
        for name in LEAN_SCOPED_GENERATOR_ANSWERS {
            jobs.push((
                (*name).to_string(),
                format!("tests/fixtures/bounded_generics/{name}.ves"),
                LeanKind::Scoped,
            ));
        }
        for name in LEAN_GENERATOR_ANSWERS {
            jobs.push((
                (*name).to_string(),
                format!("tests/fixtures/lean_extract/{name}.ves"),
                LeanKind::Generator(name),
            ));
        }
        for name in LEAN_GENERATOR_DECLINES {
            jobs.push((
                (*name).to_string(),
                format!("tests/fixtures/lean_extract/{name}.ves"),
                LeanKind::Decline,
            ));
        }
        // A callback this model does not cover is declined, not modelled wrongly.
        for (label, fixture, from, to) in LEAN_CALLBACK_DECLINED_VARIANTS {
            let original = std::fs::read_to_string(
                repo.join(format!("tests/fixtures/lean_extract/{fixture}.ves")),
            )
            .unwrap_or_else(|e| panic!("reading {fixture}: {e}"));
            assert!(original.contains(from), "{fixture} has no `{from}`");
            let path = dir.join(format!("{label}.ves"));
            std::fs::write(&path, original.replace(from, to)).unwrap();
            jobs.push((
                (*label).to_string(),
                path.to_string_lossy().into_owned(),
                LeanKind::Decline,
            ));
        }
        let workers = gate_worker_count(LEAN_EMIT_CASE_MIB);
        let answers = run_parallel(&jobs, workers, |_, (_, path, _)| {
            let argv: Vec<String> = ["vesper", "emit", path.as_str(), "--emit", "lean"]
                .iter()
                .map(|a| a.to_string())
                .collect();
            let answer = cli
                .prepared
                .answer(&argv, &repo)
                .unwrap_or_else(|e| panic!("vesper {argv:?} trapped: {e}"));
            (argv, answer)
        });
        let mut wrong = Vec::new();
        for ((name, _, kind), (argv, answer)) in jobs.into_iter().zip(answers) {
            match kind {
                LeanKind::Scoped => {
                    if answer.code != 0 || !answer.stdout.starts_with(LEAN_MODULE_HEAD.as_bytes()) {
                        wrong.push(format!("{name} should answer:\n{}", show(&answer)));
                    }
                }
                LeanKind::Generator(gen_name) => {
                    if answer.code != 0 || !answer.stdout.starts_with(LEAN_MODULE_HEAD.as_bytes()) {
                        wrong.push(format!("{name} should answer:\n{}", show(&answer)));
                    }
                    let text = String::from_utf8_lossy(&answer.stdout);
                    if LEAN_CALLBACK_ANSWERS.contains(&gen_name)
                        && !text.contains(LEAN_CALLBACK_MODEL)
                    {
                        wrong.push(format!("{name} should model its callback first-order"));
                    }
                }
                LeanKind::Decline => {
                    if !is_decline(&answer, &argv[1..]) {
                        wrong.push(format!("{name} should decline:\n{}", show(&answer)));
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}
