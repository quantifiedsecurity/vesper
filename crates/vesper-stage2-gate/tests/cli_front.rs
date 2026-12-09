//! The Rust-free `vesper` (packages/vesper-cli) against the shipped
//! compiler on the front-end commands, `check` and `emit` (hybrid deletion
//! E2, #2922, part of #1397).
//!
//! Stage B (today's Stage 2 built by itself, as `//:vesper-cli.wasm` is
//! built) builds `@vesper/cli` into a component, which runs in process under Wasmtime
//! until Stage 2 links it natively (crates/vesper-port-harness/tests/
//! stage2_executable.rs). Each case runs both compilers with the same
//! arguments in the repository root. An answer that says the command is
//! not in the Rust-free `vesper` yet is a decline; every other answer must
//! equal the shipped compiler's byte for byte: exit status, stdout and
//! stderr.
//!
//! Cargo's scheduled bootstrap job supplies [`DEFAULT_COMPILER_ENV`] as
//! the reference compiler when [`REFERENCE_ENV`] is absent.
//!
//! The cases are every single-file `.ves` source under the corpus roots
//! (outside a package), as `check`, `check --json`, `lint` and `doc` (each
//! with and without `--json`), `forge check|expand|lean|migrate` (#6623),
//! `emit --emit cst` and
//! `emit --emit interface` (with and without `--package`),
//! and each one with a syntax error appended. Beside them run the
//! option and usage cases of `lint`, `forge`, `doc` and `test` ([`OPTION_CASES`],
//! @vesper/cli-engine-commands, #2921), whose engines the Rust-free `vesper`
//! still refuses (also a decline). The reference compiler is
//! [`REFERENCE_ENV`]; without it the test says so and passes, unless it
//! runs under Bazel.
mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::cli::Answer;
use support::*;

/// The shipped `vesper` to compare with.
const REFERENCE_ENV: &str = "VESPER";
/// The Rust-free `vesper`, relative to the repository.
const CLI_PACKAGE: &str = "packages/vesper-cli";
/// The unimplemented pass and backend messages of the CLI front end.
const PASS_NOT_YET: &str = "not yet in the Rust-free vesper (#2922)";
const BACKEND_NOT_YET: &str = "this command's backend is not yet in the Rust-free vesper (#2922)";
/// The rest of the CLI's message after a command name.
const COMMAND_NOT_YET: &str = ": not yet in the Rust-free vesper (#2831)";
/// The rest of the engine refusal after a command name.
const ENGINE_REFUSED: &str = "` is not available in the Rust-free vesper yet: its engine is still the Rust compiler's (#1996)";
/// Help, option and usage cases that run without an engine. The common CLI
/// help is printed directly and by compile commands. The command-specific
/// options are handled by @vesper/cli-engine-commands (#2921).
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
/// load (#4224): `check` loads the package first, and the driver reports a
/// manifest or I/O error of the load in Vesper.
const PACKAGE_ROOTS: &[&str] = &[
    "tests/fixtures/packages/reject",
    "tests/fixtures/packages/accept",
];
/// Repository packages that import `.vsys` libraries: their `check` must be
/// answered, not declined, and as the shipped compiler answers it (#6504).
const VSYS_PACKAGES: &[&str] = &["packages/vesper-driver-engines", "packages/vesper-std/fs"];
/// Sources past this size are left out (the front end's display profile
/// prints them raw, which the syntax cases already cover).
const MAX_SOURCE_BYTES: u64 = 256 * 1024;
/// Appended to a source for its syntax-error case: an item that does not
/// parse.
const SYNTAX_ERROR: &str = "\nfn broken( {\n";
/// The progress meter: at least this many cases must be answered (not
/// declined), all of them as the shipped compiler answers. Raise it as the
/// front end grows. It was 3463 until #3029 (checked diagnostics) made the
/// checker decline three sources it used to answer, each in 4 cases:
/// lockstep/reject_type_mismatch.ves, lockstep/reject_unknown_operation.ves
/// and self_host_check/linear_temporary.ves (all under tests/fixtures). It is
/// 5150 since error-free programs answer `check` (#3934) and `emit hir
/// --no-ast-opt`, and 7141 since `emit --emit ir` answers (#4084). The AST
/// 7272 since the package load answers its manifest and I/O errors (#4224), and
/// 7672 since the wasm build reads packages at all (an OS, a lexical
/// `canonicalize`, #4321), and 7686 since the Vesper checker answers the
/// packages whose diagnostics it computes (the merged module), and 7714 since
/// the post-checks run over it too, and 7859 since `emit hir` and `emit ir`
/// answer packages (and the gate runs those cases), and 7863 since a graph
/// with sugar regions answers, and 7869 since its diagnostics print against
/// the expanded text as the compiler's do, and 9543 since `emit hir` writes
/// the parse as it is without the AST optimizer (untyped `let`s included) and
/// the optimizer's `let` annotations spell function and effect-row types
/// (#6519), and 11537 since `emit --emit lean` answers (#6558: 997 of the
/// 1,074 sources, with and without `--no-ast-opt`), and 11563 since the
/// extractor's 13 remaining sources answer as Rust does (#6583: or-patterns,
/// slice intervals, and Rust's own refusals as the command's error), and
/// 11586 since `proof-audit` and `verify --refute` route (#6603: 23 option
/// cases), and 12357 measured once wide literals, region rewinds and open-row
/// calls certify in the post-checks (#6589; `emit --emit lean` 1023 of 1074), and
/// 12368 once element views do (`emit --emit lean` 1024), 12413 once an
/// element of a sequence or slice place is lent `inout` (#6699), and 12550
/// since `lint` of a standalone file answers when the analysis finds nothing
/// but the field shorthand lint (#6616: 248 of the 1,074 cases), and 15199
/// since `forge` answers the input stages and the strict macro parse (#6623:
/// 2,580 of the 4,296 corpus cases, with every `forge` option case), and
/// about 17,000 once `doc` of a standalone file answers every error before it
/// writes the page (#6617: 900 of 1,075 cases each, with and without `--json`).
/// The AST
/// optimizer in Vesper (`emit hir` with it on) answers more (711 of the
/// 1,008 sources' cases, measured before #4084). The default
/// `emit --emit ir` answers a program the AST optimizer leaves unchanged
/// (#4222; +150 on the 7141 base).
const MIN_ANSWERED: usize = 16900;
/// Sources whose `emit --emit hir` the AST optimizer in Vesper rewrites to an
/// equal-cost term other than the shipped compiler's (the `egg` extraction
/// order between equal-cost terms, which the Vesper search does not emulate;
/// the same four sources as `OPTIMIZE_EQUAL_COST_TIES` of
/// crates/vesper-hybrid/tests/driver.rs). Their stdout may differ from the
/// shipped compiler's; the exit status and stderr may not.
const OPTIMIZE_EQUAL_COST_TIES: &[&str] = &[
    "examples/traits/shapes.ves",
    "tests/fixtures/bounded_generics/nested.ves",
    "tests/fixtures/native_handlers/shared_locals.ves",
    "tests/fixtures/wide_literals.ves",
];
/// The tensor programs `run` answers as the shipped compiler does: none runs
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
/// The eBPF programs `build --target bpf` compiles (#6558, slice C): the
/// fixtures of tests/self_host_ebpf_backend.rs.
const BPF_FIXTURES: &str = "tests/fixtures/ebpf_backend";
/// The programs of those fixtures the Rust-free `vesper` must build.
const MIN_BPF_ANSWERS: usize = 3;

/// The wasm backend's own fixtures and the target `build` compiles them for
/// (#6558, slice E).
const WASM_FIXTURES: &str = "tests/fixtures/wasm_backend";
/// The Rust wasm backend's refusal of a construct it does not lower (an IR
/// operation, an integer `bit_xor`, `usize`, `u128`, ...), which the Vesper
/// backend does.
const RUST_WASM_UNSUPPORTED_OPERATION: &str = "wasm32-wasip2: unsupported ";
/// Sources whose component is run-equal, not byte-equal, to the Rust
/// backend's: the Vesper backend reclaims region memory and lowers runtime
/// sequence operations differently (tests/self_host_wasm_backend.rs compares
/// those modules by running them). The build must still succeed with the
/// same output text.
const WASM_RUN_EQUAL_SOURCES: &[&str] = &[
    "tests/fixtures/regions/accounting.ves",
    "tests/fixtures/regions/aggregates.ves",
    "tests/fixtures/regions/commit_reclaim.ves",
    "tests/fixtures/regions/fault_bound.ves",
    "tests/fixtures/regions/fault_stale.ves",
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
/// Fewest wasm builds the Vesper CLI must answer (not decline).
const MIN_WASM_ANSWERS: usize = 400;
/// The target a library build names (the host triple is empty under WASI).
const LIB_TARGET: &str = "x86_64-unknown-linux-gnu";
/// A package with `.vsys` imports: `build --tee` refuses it as the shipped
/// compiler does (a link and a measurement cannot run under WASI, so the
/// refusals are what the gate compares, #6619).
const VSYS_PACKAGE: &str = "crates/vesper-port-harness/tests/stage2_executable/vsys_stdout";
/// The package an `emit --emit interface` case exports under.
const INTERFACE_PACKAGE: &str = "@demo/corpus";
/// The programs `build --codegen verified` compiles (#6558, slice D): the
/// fixtures of tests/self_host_verified_codegen.rs.
const VERIFIED_FIXTURES: &str = "tests/fixtures/verified_codegen";
/// The programs of those fixtures the Rust-free `vesper` must build.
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
/// The sources `migrate --call-modes` rewrites (#6659): the corpus files that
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
/// At least this many call-mode cases answer as the shipped compiler does and
/// change their source (a decline is not counted).
const MIN_CALL_MODE_REWRITES: usize = 20;
/// At least this many of them rewrite a module of a package.
const MIN_CALL_MODE_PACKAGE_REWRITES: usize = 2;
/// A package whose modules call each other with their markers missing.
const CALL_MODE_PACKAGE_MANIFEST: &str =
    "[package]\nname = \"@test/call-modes\"\nversion = \"0.1.0\"\nedition = \"2026\"\n";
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
/// Sources with no macro that `forge` binds, checks and derives itself (#6623
/// slice 2): each outcome of the stages after the macro parse, by name.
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
];
/// Input cases the Rust-free `vesper forge` must answer (not decline).
const MIN_FORGE_INPUT_ANSWERS: usize = 290;
/// Differing answers printed in full before the rest are only counted.
const MAX_SHOWN: usize = 8;
/// The reference compiler already built by the scheduled bootstrap job.
/// `CLI_FRONT_DUMP=<dir>` keeps both outputs of a build whose bytes differ.
const DUMP_ENV: &str = "CLI_FRONT_DUMP";
const DEFAULT_COMPILER_ENV: &str = "VESPER_DEFAULT_COMPILER";

/// The arguments of each case over one source path.
fn commands(path: &str) -> Vec<Vec<String>> {
    let s = |v: &[&str]| v.iter().map(|a| a.to_string()).collect();
    vec![
        s(&["check", path]),
        s(&["check", path, "--json"]),
        s(&["lint", path]),
        s(&["lint", "--json", path]),
        s(&["doc", path]),
        s(&["doc", "--json", path]),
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

fn bazel() -> bool {
    std::env::var_os("TEST_SRCDIR").is_some()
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
fn check_rewritten_ir(cli: &Compiler, exe: &Path, _repo: &Path, dir: &Path) {
    let input = dir.join("rewritten-ir.ves");
    std::fs::write(&input, "fn main() -> i64 { wrapping_add(40, 2) }\n").unwrap();
    assert_emitted_ir(cli, exe, dir, Path::new("rewritten-ir.ves"), &[]);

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
    let optimized = assert_emitted_ir(cli, exe, dir, Path::new("rewritten-package"), &[]);
    let original = assert_emitted_ir(
        cli,
        exe,
        dir,
        Path::new("rewritten-package"),
        &["--no-ast-opt"],
    );
    assert_ne!(optimized.stdout, original.stdout, "expected an AST rewrite");
}

/// `run` and `build --lib` of each valid tensor fixture answer as the shipped
/// compiler or decline.
fn check_tensor_programs(cli: &Compiler, exe: &Path, repo: &Path, dir: &Path) {
    let mut answered = 0;
    for entry in fixture_entries(&repo.join(TENSOR_FIXTURES)) {
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "ves") {
            continue;
        }
        let rel = path
            .strip_prefix(repo)
            .unwrap_or_else(|err| {
                panic!("fixture {} outside the repository: {err}", path.display())
            })
            .to_string_lossy()
            .replace('\\', "/");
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
            let argv: Vec<_> = std::iter::once(String::from("vesper"))
                .chain(args.iter().cloned())
                .collect();
            let ours = cli
                .prepared
                .answer(&argv, repo)
                .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
            if is_decline(&ours, &args) {
                continue;
            }
            answered += 1;
            let theirs = reference(exe, &args, repo);
            assert!(
                ours == theirs,
                "vesper {args:?} differs from the shipped compiler:\n=== ours\n{}=== shipped\n{}",
                show(&ours),
                show(&theirs)
            );
        }
    }
    assert!(
        answered >= MIN_TENSOR_ANSWERS,
        "only {answered} tensor commands answered"
    );
}

/// `build --lib` of each [`EXPORT_REFUSALS`] library answers as the shipped
/// compiler does.
fn check_export_refusals(cli: &Compiler, exe: &Path, dir: &Path) {
    let mut answered = 0;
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
        let argv: Vec<_> = std::iter::once(String::from("vesper"))
            .chain(args.iter().cloned())
            .collect();
        let ours = cli
            .prepared
            .answer(&argv, dir)
            .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
        if is_decline(&ours, &args) {
            continue;
        }
        answered += 1;
        let theirs = reference(exe, &args, dir);
        assert!(
            ours == theirs,
            "vesper {args:?} differs from the shipped compiler:\n=== ours\n{}=== shipped\n{}",
            show(&ours),
            show(&theirs)
        );
    }
    assert!(
        answered >= MIN_EXPORT_REFUSALS,
        "only {answered} export refusals answered"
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

/// `forge` of the input-stage cases answers as the shipped compiler does, or
/// declines.
fn check_forge_inputs(cli: &Compiler, exe: &Path, repo: &Path, dir: &Path) {
    let work = dir.join("forge-inputs");
    std::fs::create_dir_all(&work).unwrap();
    let (mut answered, mut declined, mut shown) = (0usize, 0usize, Vec::new());
    for args in forge_input_cases(repo, &work) {
        let argv: Vec<_> = std::iter::once(String::from("vesper"))
            .chain(args.iter().cloned())
            .collect();
        let ours = cli
            .prepared
            .answer(&argv, repo)
            .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
        if is_decline(&ours, &args) {
            declined += 1;
            continue;
        }
        answered += 1;
        let theirs = reference(exe, &args, repo);
        if ours != theirs && shown.len() < MAX_SHOWN {
            shown.push(format!(
                "vesper {}\n=== ours\n{}=== shipped\n{}",
                args.join(" "),
                show(&ours),
                show(&theirs)
            ));
        }
    }
    eprintln!("forge inputs: {answered} answered, {declined} declined");
    assert!(
        shown.is_empty(),
        "forge input answers differ from the shipped compiler:\n{}",
        shown.join("\n")
    );
    assert!(
        answered >= MIN_FORGE_INPUT_ANSWERS,
        "only {answered} forge input cases answered"
    );
}

/// `build --tee` of a package with `.vsys` imports is refused as the shipped
/// compiler refuses it, and builds nothing.
fn check_tee_refusals(cli: &Compiler, exe: &Path, repo: &Path, dir: &Path) {
    let args = vec![
        String::from("build"),
        String::from(VSYS_PACKAGE),
        String::from("--tee"),
        String::from("--target"),
        String::from(LIB_TARGET),
        String::from("-o"),
        dir.join("tee.out").to_string_lossy().into_owned(),
    ];
    let argv: Vec<_> = std::iter::once(String::from("vesper"))
        .chain(args.iter().cloned())
        .collect();
    let ours = cli
        .prepared
        .answer(&argv, repo)
        .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
    assert!(
        !is_decline(&ours, &args),
        "vesper {args:?} declined:\n{}",
        show(&ours)
    );
    let theirs = reference(exe, &args, repo);
    assert!(
        ours == theirs,
        "vesper {args:?} differs from the shipped compiler:\n=== ours\n{}=== shipped\n{}",
        show(&ours),
        show(&theirs)
    );
    assert!(
        !dir.join("tee.out").exists() && !dir.join("tee.vesper.o").exists(),
        "a refused --tee build left files behind"
    );
}

/// Sources `build --target bpf` rejects with diagnostics: a syntax error and
/// a type error, each answered with the diagnostics' count and codes as the
/// shipped compiler words them.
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
/// The accepted programs the Rust-free `vesper` must build.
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
/// The rejected sources the Rust-free `vesper` must answer.
const MIN_BPF_REJECT_ANSWERS: usize = 2;
/// The out-of-subset programs the Rust-free `vesper` must answer.
const MIN_BPF_SUBSET_ANSWERS: usize = 18;

/// `build --target bpf` of the source at `path` (relative to the repository,
/// or absolute) answers as the shipped compiler does, with the same object
/// bytes, or declines: whether it answered.
fn check_bpf_source(
    cli: &Compiler,
    exe: &Path,
    repo: &Path,
    dir: &Path,
    path: &str,
    differences: &mut Vec<String>,
) -> bool {
    check_target_source(cli, exe, repo, dir, path, "bpf", differences)
}

/// Whether the shipped compiler's answer is the Rust wasm backend's refusal of
/// an IR operation it does not lower.
fn refused_by_rust_wasm_backend(answer: &Answer) -> bool {
    answer.code == 1
        && std::str::from_utf8(&answer.stderr)
            .is_ok_and(|stderr| stderr.contains(RUST_WASM_UNSUPPORTED_OPERATION))
}

/// `build --target <target>` of the source at `path` answers as the shipped
/// compiler does, with the same output bytes, or declines: whether it
/// answered.
fn check_target_source(
    cli: &Compiler,
    exe: &Path,
    repo: &Path,
    dir: &Path,
    path: &str,
    target: &str,
    differences: &mut Vec<String>,
) -> bool {
    let object = dir.join(format!("{target}.out"));
    let args = vec![
        String::from("build"),
        String::from(path),
        String::from("--target"),
        String::from(target),
        String::from("-o"),
        object.to_string_lossy().into_owned(),
    ];
    let argv: Vec<_> = std::iter::once(String::from("vesper"))
        .chain(args.iter().cloned())
        .collect();
    let _ = std::fs::remove_file(&object);
    let ours = cli
        .prepared
        .answer(&argv, repo)
        .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
    if is_decline(&ours, &args) {
        return false;
    }
    let our_object = std::fs::read(&object).ok();
    let _ = std::fs::remove_file(&object);
    let theirs = reference(exe, &args, repo);
    let their_object = std::fs::read(&object).ok();
    if target == WASM_TARGET && ours.code == 0 && refused_by_rust_wasm_backend(&theirs) {
        // The Vesper wasm backend lowers an operation the Rust backend
        // refuses (a gap of the Rust backend, not a difference of the port).
        eprintln!("wasm build of {path} succeeds where the shipped Rust backend refuses");
        return true;
    }
    if ours != theirs {
        differences.push(format!(
            "vesper {args:?} differs from the shipped compiler:\n=== ours\n{}=== shipped\n{}",
            show(&ours),
            show(&theirs)
        ));
    } else if our_object != their_object
        && !(target == WASM_TARGET && WASM_RUN_EQUAL_SOURCES.contains(&path))
    {
        if let Ok(keep) = std::env::var(DUMP_ENV) {
            let stem = path.replace(['/', '.'], "_");
            let keep = Path::new(&keep);
            let _ = std::fs::create_dir_all(keep);
            let _ = std::fs::write(
                keep.join(format!("{stem}.ours")),
                our_object.as_deref().unwrap_or_default(),
            );
            let _ = std::fs::write(
                keep.join(format!("{stem}.shipped")),
                their_object.as_deref().unwrap_or_default(),
            );
        }
        differences.push(format!(
            "vesper {args:?} wrote another output than the shipped compiler"
        ));
    }
    true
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

/// Whether `answer` is the hand-off of a declined `migrate`: the Rust-free
/// `vesper` runs `vesper-migrate` for what it does not migrate yet, which the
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

/// What the Rust-free `migrate --call-modes` and the shipped compiler did
/// with one file.
#[derive(Default)]
struct CallModeTally {
    rewrites: usize,
    handed_off: usize,
    mismatches: usize,
    shown: Vec<String>,
}

impl CallModeTally {
    /// Runs both compilers on `name` (below `dir`) holding `source`,
    /// printing or with `--write`, and counts how they compare. Both leave
    /// the file as they found it for the next run.
    fn case(
        &mut self,
        cli: &Compiler,
        exe: &Path,
        dir: &Path,
        name: &str,
        source: &str,
        write: bool,
    ) {
        let mut args = vec![
            String::from("migrate"),
            String::from("--call-modes"),
            name.to_owned(),
        ];
        if write {
            args.push(String::from("--write"));
        }
        let argv: Vec<_> = std::iter::once(String::from("vesper"))
            .chain(args.iter().cloned())
            .collect();
        let file = dir.join(name);
        std::fs::write(&file, source).unwrap();
        let ours = cli
            .prepared
            .answer(&argv, dir)
            .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
        let written = std::fs::read(&file).unwrap();
        std::fs::write(&file, source).unwrap();
        if is_migrate_hand_off(&ours) || (write && is_unwritable_host(&ours)) {
            self.handed_off += 1;
            return;
        }
        let theirs = reference(exe, &args, dir);
        let reference_written = std::fs::read(&file).unwrap();
        std::fs::write(&file, source).unwrap();
        if ours == theirs && written == reference_written {
            let changed = if write {
                reference_written != source.as_bytes()
            } else {
                theirs.stdout != source.as_bytes()
            };
            self.rewrites += usize::from(theirs.code == 0 && changed);
        } else {
            self.mismatches += 1;
            if self.shown.len() < MAX_SHOWN {
                self.shown.push(format!(
                    "vesper {args:?}\n=== ours\n{}=== shipped\n{}",
                    show(&ours),
                    show(&theirs)
                ));
            }
        }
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
/// with theirs removed answers as the shipped compiler does, with the same
/// rewritten file, or hands the file off.
fn check_call_modes(cli: &Compiler, exe: &Path, repo: &Path, dir: &Path) {
    let calls = dir.join("calls");
    std::fs::create_dir_all(&calls).unwrap();
    let mut sources: Vec<String> = CALL_MODE_SOURCES.iter().map(|s| s.to_string()).collect();
    for rel in corpus(repo) {
        let text = std::fs::read_to_string(repo.join(&rel)).unwrap_or_default();
        let stripped = without_markers(&text);
        if stripped != text {
            sources.push(stripped);
        }
    }
    let mut tally = CallModeTally::default();
    for (i, source) in sources.iter().enumerate() {
        for write in [false, true] {
            let name = format!("calls/{i}{}.ves", if write { "w" } else { "" });
            tally.case(cli, exe, dir, &name, source, write);
        }
    }
    let standalone = tally.rewrites;
    for (i, package) in package_dirs(repo).iter().enumerate() {
        let copy = dir.join(format!("call-package-{i}"));
        copy_package(&repo.join(package), &copy);
        for rel in ves_files_below(&copy) {
            let text = std::fs::read_to_string(copy.join(&rel)).unwrap_or_default();
            let stripped = without_markers(&text);
            if stripped == text {
                continue;
            }
            let name = format!("call-package-{i}/{rel}");
            for write in [false, true] {
                tally.case(cli, exe, dir, &name, &stripped, write);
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
            tally.case(cli, exe, dir, &format!("call-handmade/{rel}"), text, write);
        }
    }
    let in_packages = tally.rewrites - standalone;
    eprintln!(
        "migrate --call-modes: {} rewrites match the shipped compiler ({in_packages} in packages), \
         {} handed off, {} differ",
        tally.rewrites, tally.handed_off, tally.mismatches
    );
    assert!(tally.mismatches == 0, "{}", tally.shown.join("\n"));
    assert!(
        standalone >= MIN_CALL_MODE_REWRITES,
        "only {standalone} call-mode cases rewrote a source"
    );
    assert!(
        in_packages >= MIN_CALL_MODE_PACKAGE_REWRITES,
        "only {in_packages} call-mode cases rewrote a package module"
    );
}

/// `build --target bpf` of each eBPF fixture, and of the rejected sources,
/// answers as the shipped compiler does, or declines.
fn check_bpf_programs(cli: &Compiler, exe: &Path, repo: &Path, dir: &Path) {
    let mut differences = Vec::new();
    let mut answered = 0;
    for entry in fixture_entries(&repo.join(BPF_FIXTURES)) {
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "ves") {
            continue;
        }
        let rel = path
            .strip_prefix(repo)
            .unwrap_or_else(|err| {
                panic!("fixture {} outside the repository: {err}", path.display())
            })
            .to_string_lossy()
            .replace('\\', "/");
        if check_bpf_source(cli, exe, repo, dir, &rel, &mut differences) {
            answered += 1;
        }
    }
    assert!(
        answered >= MIN_BPF_ANSWERS,
        "only {answered} eBPF builds answered"
    );
    let mut rejected = 0;
    for (name, source) in BPF_REJECTS {
        let path = dir.join(name);
        std::fs::write(&path, source)
            .unwrap_or_else(|err| panic!("write {}: {err}", path.display()));
        if check_bpf_source(
            cli,
            exe,
            repo,
            dir,
            &path.to_string_lossy(),
            &mut differences,
        ) {
            rejected += 1;
        }
    }
    assert!(
        rejected >= MIN_BPF_REJECT_ANSWERS,
        "only {rejected} rejected eBPF sources answered"
    );
    let mut accepted = 0;
    for (name, body) in BPF_ACCEPTED {
        let path = dir.join(name);
        std::fs::write(&path, format!("{BPF_PRELUDE}{body}"))
            .unwrap_or_else(|err| panic!("write {}: {err}", path.display()));
        if check_bpf_source(
            cli,
            exe,
            repo,
            dir,
            &path.to_string_lossy(),
            &mut differences,
        ) {
            accepted += 1;
        }
    }
    assert!(
        accepted >= MIN_BPF_ACCEPTED_ANSWERS,
        "only {accepted} accepted eBPF sources built"
    );
    let mut refused = 0;
    for (name, body) in BPF_OUT_OF_SUBSET {
        let path = dir.join(name);
        std::fs::write(&path, format!("{BPF_PRELUDE}{body}"))
            .unwrap_or_else(|err| panic!("write {}: {err}", path.display()));
        if check_bpf_source(
            cli,
            exe,
            repo,
            dir,
            &path.to_string_lossy(),
            &mut differences,
        ) {
            refused += 1;
        }
    }
    assert!(
        differences.is_empty(),
        "{} eBPF answers differ from the shipped compiler:\n{}",
        differences.len(),
        differences.join("\n")
    );
    assert!(
        refused >= MIN_BPF_SUBSET_ANSWERS,
        "only {refused} out-of-subset eBPF sources answered"
    );
}

fn assert_emitted_ir(
    cli: &Compiler,
    exe: &Path,
    repo: &Path,
    input: &Path,
    flags: &[&str],
) -> Answer {
    let mut args = vec![
        String::from("emit"),
        input.to_string_lossy().into_owned(),
        String::from("--emit"),
        String::from("ir"),
    ];
    args.extend(flags.iter().map(|flag| String::from(*flag)));
    let argv: Vec<_> = std::iter::once(String::from("vesper"))
        .chain(args.iter().cloned())
        .collect();
    let ours = cli
        .prepared
        .answer(&argv, repo)
        .unwrap_or_else(|e| panic!("rewritten IR case trapped: {e}"));
    let theirs = reference(exe, &args, repo);
    assert_eq!(ours.code, 0, "{}", show(&ours));
    assert!(
        ours == theirs,
        "rewritten IR differs from the shipped compiler:\n=== ours\n{}=== shipped\n{}",
        show(&ours),
        show(&theirs)
    );
    ours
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
    matches!(message, PASS_NOT_YET | BACKEND_NOT_YET)
        || args.first().is_some_and(|command| {
            message.strip_suffix(COMMAND_NOT_YET) == Some(command.as_str())
                || message
                    .strip_prefix("`vesper ")
                    .and_then(|rest| rest.strip_suffix(ENGINE_REFUSED))
                    == Some(command.as_str())
        })
}

/// `build --target wasm32-wasip2` of the wasm backend's fixtures and of every
/// `WASM_CORPUS_STRIDE`th corpus source answers as the shipped compiler does,
/// with the same component bytes, or declines.
fn check_wasm_programs(cli: &Compiler, exe: &Path, repo: &Path, dir: &Path) {
    let mut differences = Vec::new();
    let mut answered = 0;
    let mut paths: Vec<String> = Vec::new();
    for entry in fixture_entries(&repo.join(WASM_FIXTURES)) {
        let path = entry.path();
        if path.extension().is_some_and(|x| x == "ves") {
            let rel = path
                .strip_prefix(repo)
                .unwrap_or_else(|err| {
                    panic!("fixture {} outside the repository: {err}", path.display())
                })
                .to_string_lossy()
                .replace('\\', "/");
            paths.push(rel);
        }
    }
    paths.extend(corpus(repo).into_iter().step_by(WASM_CORPUS_STRIDE));
    for rel in &paths {
        if check_target_source(cli, exe, repo, dir, rel, WASM_TARGET, &mut differences) {
            answered += 1;
        }
    }
    eprintln!("wasm builds answered: {answered} of {}", paths.len());
    assert!(
        differences.is_empty(),
        "{} wasm build(s) differ from the shipped compiler:\n{}",
        differences.len(),
        differences.join("\n")
    );
    assert!(
        answered >= MIN_WASM_ANSWERS,
        "only {answered} wasm builds answered"
    );
}

/// `build --codegen verified` of each verified-codegen fixture, and of the
/// refused flag combinations, answers as the shipped compiler does with the
/// same executable bytes, or declines.
fn check_verified_programs(cli: &Compiler, exe: &Path, repo: &Path, dir: &Path) {
    let mut answered = 0;
    let target = dir.join("verified.out");
    let mut cases: Vec<Vec<String>> = Vec::new();
    for entry in fixture_entries(&repo.join(VERIFIED_FIXTURES)) {
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "ves") {
            continue;
        }
        let rel = path
            .strip_prefix(repo)
            .unwrap_or_else(|err| {
                panic!("fixture {} outside the repository: {err}", path.display())
            })
            .to_string_lossy()
            .replace('\\', "/");
        cases.push(vec![
            String::from("build"),
            rel,
            String::from("--codegen"),
            String::from("verified"),
            String::from("--target"),
            String::from(LIB_TARGET),
            String::from("-o"),
            target.to_string_lossy().into_owned(),
        ]);
    }
    let first = cases[0][1].clone();
    for flags in VERIFIED_FLAG_CASES {
        let mut args = vec![String::from("build"), first.clone()];
        args.extend(flags.iter().map(|flag| flag.to_string()));
        cases.push(args);
    }
    for args in cases {
        let argv: Vec<_> = std::iter::once(String::from("vesper"))
            .chain(args.iter().cloned())
            .collect();
        let _ = std::fs::remove_file(&target);
        let ours = cli
            .prepared
            .answer(&argv, repo)
            .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
        if is_decline(&ours, &args) {
            continue;
        }
        let our_binary = std::fs::read(&target).ok();
        let _ = std::fs::remove_file(&target);
        answered += 1;
        let theirs = reference(exe, &args, repo);
        let their_binary = std::fs::read(&target).ok();
        assert!(
            ours == theirs,
            "vesper {args:?} differs from the shipped compiler:\n=== ours\n{}=== shipped\n{}",
            show(&ours),
            show(&theirs)
        );
        assert!(
            our_binary == their_binary,
            "vesper {args:?} wrote another executable than the shipped compiler"
        );
    }
    eprintln!("verified builds answered: {answered}");
    assert!(
        answered >= MIN_VERIFIED_ANSWERS + VERIFIED_FLAG_CASES.len(),
        "only {answered} verified builds answered"
    );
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
/// a native process reports `EISDIR`, so only a native run can compare it.)
/// How much of each differing facts file is printed.
const MAX_DIFFERENCE_HEAD: usize = 400;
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
const GROWTH_REFUSAL_KIND: &str = "\"budget\"";
const GROWTH_BINDINGS: &[usize] = &[3, 9, 10, 11, 12, 14, 15, 16, 25];

/// Sources of the tuple growth envelope (`tuple_growth.rs`): each name and
/// text. Those the shipped compiler refuses with a `budget` fallback must be
/// answered by the Rust-free `chroma`, not declined.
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

/// `vesper tool-facts` answers as the shipped compiler: the exit status,
/// both streams and the facts file, over the argument cases and `publish`
/// of every corpus source (and its syntax-error twin).
fn check_tool_facts(cli: &Compiler, exe: &Path, repo: &Path, dir: &Path) {
    let fixtures = dir.join("tool-facts");
    std::fs::create_dir_all(&fixtures).unwrap();
    tool_facts_fixtures(&fixtures);
    let fixtures_text = fixtures.to_string_lossy().into_owned();
    let ours_out = dir.join("ours.json");
    let theirs_out = dir.join("theirs.json");
    let mut cases: Vec<(&Path, Vec<String>)> = TOOL_FACTS_CASES
        .iter()
        .map(|case| {
            (
                dir,
                std::iter::once("tool-facts")
                    .chain(case.iter().copied())
                    .map(String::from)
                    .collect(),
            )
        })
        .collect();
    let sources = corpus(repo);
    let broken = dir.join("tool-facts-broken");
    std::fs::create_dir_all(&broken).unwrap();
    let mut inputs: Vec<(String, PathBuf)> = Vec::new();
    for (i, rel) in sources.iter().enumerate() {
        inputs.push((rel.clone(), repo.join(rel)));
        let mut text = std::fs::read(repo.join(rel)).unwrap();
        text.extend_from_slice(SYNTAX_ERROR.as_bytes());
        let twin = broken.join(format!("{i}.ves"));
        std::fs::write(&twin, text).unwrap();
        inputs.push((format!("broken/{i}.ves"), twin));
    }
    for (n, (_, path)) in inputs.iter().enumerate() {
        let package = TOOL_FACTS_PACKAGES[n % TOOL_FACTS_PACKAGES.len()];
        cases.push((
            dir,
            [
                "tool-facts",
                "publish",
                "--source",
                &path.to_string_lossy(),
                "--package",
                package,
                "--out",
                "{out}",
            ]
            .iter()
            .map(|a| a.to_string())
            .collect(),
        ));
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
    // The `chroma` cases the shipped compiler answers with a `budget` fallback
    // for a growth fixture: declining them would hide a refusal this port misses.
    let mut refusals: std::collections::BTreeSet<Vec<String>> = Default::default();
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
        cases.push((dir, chroma("chroma", &[])));
        // The callout spans: the fallback's own span (from the shipped
        // compiler) and its first byte, then fixed windows.
        let mut spans = vec![(0, 1), (8, 16), (0, SHOT_WHOLE_SPAN)];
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
        reference(exe, &probe_args, dir);
        if label.starts_with("grow-")
            && std::fs::read_to_string(&probe).is_ok_and(|json| json.contains(GROWTH_REFUSAL_KIND))
        {
            refusals.insert(chroma("chroma", &[]));
        }
        if let Some((start, end)) = std::fs::read_to_string(&probe)
            .ok()
            .and_then(|json| fallback_span(&json))
        {
            spans.extend([
                (start, end),
                (start, start + 1),
                (start.saturating_sub(1), end),
            ]);
        }
        cases.push((dir, chroma("shot", &spans)));
    }
    let (mut answered, mut declined, mut mismatches) = (0usize, 0usize, 0usize);
    let mut shown = Vec::new();
    for (cwd, template) in cases {
        let fill = |out: &Path| -> Vec<String> {
            template
                .iter()
                .map(|a| {
                    a.replace("{out}", &out.to_string_lossy())
                        .replace("{dir}", &fixtures_text)
                })
                .collect()
        };
        let _ = std::fs::remove_file(&ours_out);
        let _ = std::fs::remove_file(&theirs_out);
        let args = fill(&ours_out);
        let mut argv = vec!["vesper".to_string()];
        argv.extend(args.iter().cloned());
        let ours = cli
            .prepared
            .answer(&argv, cwd)
            .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
        if is_decline(&ours, &args) {
            assert!(
                !refusals.contains(&args),
                "vesper {args:?} declined a refusal the shipped compiler answers"
            );
            declined += 1;
            continue;
        }
        answered += 1;
        let theirs = reference(exe, &fill(&theirs_out), cwd);
        // The facts file's path is in the arguments of both sides only.
        let facts = |path: &Path| std::fs::read(path).ok();
        let ours_stderr =
            String::from_utf8_lossy(&ours.stderr).replace(&*ours_out.to_string_lossy(), "{out}");
        let theirs_stderr = String::from_utf8_lossy(&theirs.stderr)
            .replace(&*theirs_out.to_string_lossy(), "{out}");
        if ours.code != theirs.code
            || ours.stdout != theirs.stdout
            || ours_stderr != theirs_stderr
            || facts(&ours_out) != facts(&theirs_out)
        {
            mismatches += 1;
            let head = |path: &Path| {
                let bytes = std::fs::read(path).unwrap_or_default();
                String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_DIFFERENCE_HEAD)]).into_owned()
            };
            eprintln!(
                "differs: {}\n  ours:    {}\n  shipped: {}",
                args.join(" "),
                head(&ours_out),
                head(&theirs_out)
            );
            if shown.len() < MAX_SHOWN {
                shown.push(format!(
                    "vesper {}\n=== ours\n{}facts: {:?}\n=== shipped\n{}facts: {:?}",
                    args.join(" "),
                    show(&ours),
                    facts(&ours_out).map(|b| String::from_utf8_lossy(&b).into_owned()),
                    show(&theirs),
                    facts(&theirs_out).map(|b| String::from_utf8_lossy(&b).into_owned()),
                ));
            }
        }
    }
    eprintln!("tool-facts: {answered} answered ({mismatches} differ), {declined} declined");
    assert!(
        mismatches == 0,
        "{mismatches} tool-facts answers differ from the shipped compiler:\n{}",
        shown.join("\n")
    );
    assert!(
        answered >= MIN_TOOL_FACTS_ANSWERS,
        "{answered} tool-facts cases answered, fewer than {MIN_TOOL_FACTS_ANSWERS}"
    );
}

#[test]
fn tool_facts_answers_as_the_shipped_compiler() {
    with_large_stack(|| {
        let Some(exe) = std::env::var_os(REFERENCE_ENV)
            .or_else(|| std::env::var_os(DEFAULT_COMPILER_ENV))
            .map(PathBuf::from)
        else {
            assert!(
                !bazel(),
                "set {REFERENCE_ENV} or {DEFAULT_COMPILER_ENV} under Bazel"
            );
            eprintln!(
                "skipped: set {REFERENCE_ENV} or {DEFAULT_COMPILER_ENV} to the shipped vesper"
            );
            return;
        };
        let exe = std::path::absolute(&exe).unwrap();
        let repo = repo();
        let dir = fresh("tool-facts");
        let b = stage_a(&dir).next_wide(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build(&dir, &[CLI_PACKAGE, "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building {CLI_PACKAGE}:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));
        check_tool_facts(&cli, &exe, &repo, &dir);
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn cli_front_answers_as_the_shipped_compiler() {
    with_large_stack(|| {
        let Some(exe) = std::env::var_os(REFERENCE_ENV)
            .or_else(|| std::env::var_os(DEFAULT_COMPILER_ENV))
            .map(PathBuf::from)
        else {
            assert!(
                !bazel(),
                "set {REFERENCE_ENV} or {DEFAULT_COMPILER_ENV} under Bazel"
            );
            eprintln!(
                "skipped: set {REFERENCE_ENV} or {DEFAULT_COMPILER_ENV} to the shipped vesper"
            );
            return;
        };
        let exe = std::path::absolute(&exe).unwrap();
        let repo = repo();
        let dir = fresh("cli-front");
        let b = stage_a(&dir).next_wide(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build(&dir, &[CLI_PACKAGE, "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building {CLI_PACKAGE}:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));
        check_rewritten_ir(&cli, &exe, &repo, &dir);
        check_tensor_programs(&cli, &exe, &repo, &dir);
        check_bpf_programs(&cli, &exe, &repo, &dir);
        check_wasm_programs(&cli, &exe, &repo, &dir);
        check_export_refusals(&cli, &exe, &dir);
        check_tee_refusals(&cli, &exe, &repo, &dir);
        check_verified_programs(&cli, &exe, &repo, &dir);
        check_call_modes(&cli, &exe, &repo, &dir);
        check_forge_inputs(&cli, &exe, &repo, &dir);

        let sources: Vec<String> = corpus(&repo);
        let broken = dir.join("broken");
        std::fs::create_dir_all(&broken).unwrap();
        let mut malformed = Vec::with_capacity(sources.len());
        for (i, rel) in sources.iter().enumerate() {
            let mut text = std::fs::read(repo.join(rel)).unwrap();
            text.extend_from_slice(SYNTAX_ERROR.as_bytes());
            let rel_broken = format!("broken/{i}.ves");
            std::fs::write(dir.join(&rel_broken), text).unwrap();
            malformed.push(rel_broken);
        }
        let source_count = sources.len() + malformed.len();

        let (mut answered, mut declined, mut mismatches) = (0usize, 0usize, 0usize);
        let mut shown = Vec::new();
        let mut by_command: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut cases: Vec<(&Path, Vec<String>)> = sources
            .iter()
            .flat_map(|s| commands(s).into_iter().map(|c| (repo.as_path(), c)))
            .collect();
        cases.extend(
            malformed
                .iter()
                .flat_map(|s| commands(s).into_iter().map(|c| (dir.as_path(), c))),
        );
        let packages = package_dirs(&repo);
        cases.extend(
            packages
                .iter()
                .flat_map(|p| package_commands(p).into_iter().map(|c| (repo.as_path(), c))),
        );
        cases.extend(VSYS_PACKAGES.iter().flat_map(|p| {
            [vec!["check", *p], vec!["check", *p, "--json"]]
                .into_iter()
                .map(|c| (repo.as_path(), c.iter().map(|a| a.to_string()).collect()))
        }));
        cases.extend(
            OPTION_CASES
                .iter()
                .map(|c| (repo.as_path(), c.iter().map(|a| a.to_string()).collect())),
        );
        let mut vsys_declined = Vec::new();
        for (cwd, args) in cases {
            let mut argv = vec!["vesper".to_string()];
            argv.extend(args.iter().cloned());
            let ours = cli
                .prepared
                .answer(&argv, cwd)
                .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
            let key = args
                .iter()
                .filter(|a| a.starts_with('-') || !(a.contains(".ves") || packages.contains(a)))
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            let row = by_command.entry(key).or_default();
            if is_decline(&ours, &args) {
                declined += 1;
                row.1 += 1;
                if VSYS_PACKAGES.iter().any(|p| args.iter().any(|a| a == *p)) {
                    vsys_declined.push(args.join(" "));
                }
                continue;
            }
            answered += 1;
            row.0 += 1;
            let theirs = reference(&exe, &args, cwd);
            let tie = args.iter().any(|a| a == "hir")
                && !args.iter().any(|a| a == "--no-ast-opt")
                && OPTIMIZE_EQUAL_COST_TIES
                    .iter()
                    .any(|t| args.iter().any(|a| a == t));
            // A tie may differ in the HIR on stdout only.
            let same_status = ours.code == theirs.code && ours.stderr == theirs.stderr;
            if ours != theirs && !(tie && same_status) {
                mismatches += 1;
                if shown.len() < MAX_SHOWN {
                    shown.push(format!(
                        "vesper {}\n=== ours\n{}=== shipped\n{}",
                        args.join(" "),
                        show(&ours),
                        show(&theirs)
                    ));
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
            "{mismatches} answers differ from the shipped compiler:\n{}",
            shown.join("\n")
        );
        assert!(
            vsys_declined.is_empty(),
            "the Rust-free check declined packages with .vsys libraries: {vsys_declined:?}"
        );
        assert!(
            answered >= MIN_ANSWERED,
            "{answered} cases answered, fewer than {MIN_ANSWERED}"
        );
    });
}

/// The valid corpus sources (the shipped compiler's `check` exits 0) whose
/// `check` the Rust-free `vesper` still declines, each owned by a checker lane
/// (`VALID_DECLINES` of tests/self_host_check_post_checks.rs gives the cause).
/// A valid program must never decline: the list only shrinks, and the test
/// fails both when a source joins it and when one leaves it without being
/// removed.
const CHECK_VALID_DECLINES: &[&str] = &[
    // by-value `for` over a linear generator (#6554)
    "tests/fixtures/lean_extract/linear_generator.ves",
];

#[test]
fn cli_check_certifies_every_valid_program() {
    with_large_stack(|| {
        let Some(exe) = std::env::var_os(REFERENCE_ENV)
            .or_else(|| std::env::var_os(DEFAULT_COMPILER_ENV))
            .map(PathBuf::from)
        else {
            assert!(
                !bazel(),
                "set {REFERENCE_ENV} or {DEFAULT_COMPILER_ENV} under Bazel"
            );
            eprintln!(
                "skipped: set {REFERENCE_ENV} or {DEFAULT_COMPILER_ENV} to the shipped vesper"
            );
            return;
        };
        let exe = std::path::absolute(&exe).unwrap();
        let repo = repo();
        let dir = fresh("cli-check-valid");
        let b = stage_a(&dir).next_wide(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build(&dir, &[CLI_PACKAGE, "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building {CLI_PACKAGE}:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));
        let (mut valid, mut declined, mut mismatches) = (0usize, Vec::new(), Vec::new());
        for rel in corpus(&repo) {
            let args = vec!["check".to_string(), rel.clone()];
            let theirs = reference(&exe, &args, &repo);
            if theirs.code != 0 {
                continue;
            }
            valid += 1;
            let mut argv = vec!["vesper".to_string()];
            argv.extend(args.iter().cloned());
            let ours = cli
                .prepared
                .answer(&argv, &repo)
                .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
            if is_decline(&ours, &args) {
                declined.push(rel);
            } else if ours != theirs {
                mismatches.push(format!(
                    "{rel}\n=== ours\n{}=== shipped\n{}",
                    show(&ours),
                    show(&theirs)
                ));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        eprintln!("{valid} valid sources, {} declined", declined.len());
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
        let unexpected: Vec<_> = declined
            .iter()
            .filter(|rel| !CHECK_VALID_DECLINES.contains(&rel.as_str()))
            .collect();
        assert!(
            unexpected.is_empty(),
            "valid programs decline `check`: {unexpected:#?}"
        );
        let fixed: Vec<_> = CHECK_VALID_DECLINES
            .iter()
            .filter(|rel| !declined.iter().any(|d| d == *rel))
            .collect();
        assert!(
            fixed.is_empty(),
            "now certify, remove from CHECK_VALID_DECLINES: {fixed:#?}"
        );
    });
}
