//! Scalar source contracts (`{ v: T | phi }` and `inout T ~> U`), proved by the
//! Vesper checker's solver: `vesper check` accepts a program whose
//! obligations all hold and reports E1599 for one that has a counterexample.
mod support;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The refinement diagnostic of a failed or malformed contract.
const REFINEMENT: &str = "E1599";
const UNHANDLED_EFFECT: &str = "E0401";
const DECLINED: &str = "not yet in the Rust-free vesper";
const COMPOSED_CLI: &str = "VESPER_CLI_WASM";
const WASMTIME: &str = "WASMTIME_BIN";
const SOURCE_NAME: &str = "main.ves";

/// A scratch file holding `source`, removed on drop.
struct Source {
    dir: PathBuf,
    path: PathBuf,
}

impl Source {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-source-contracts-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(SOURCE_NAME);
        fs::write(&path, source).unwrap();
        Self { dir, path }
    }

    /// `vesper check --json`: whether it accepted, and the diagnostic codes.
    fn codes(&self) -> (bool, Vec<String>) {
        // With the composed Stage 2 CLI component named, run the same
        // assertions on it under wasmtime. Grant only this case's directory.
        let mut cmd = if let Some(component) = std::env::var_os(COMPOSED_CLI) {
            let mut cmd = Command::new(
                std::env::var_os(WASMTIME).expect("set WASMTIME_BIN with VESPER_CLI_WASM"),
            );
            cmd.args(["run", "--dir"])
                .arg(format!("{}::.", self.dir.display()))
                .arg(component)
                .args(["check", SOURCE_NAME]);
            cmd
        } else {
            let mut cmd = support::vesper();
            cmd.arg("check").arg(&self.path);
            cmd
        };
        let out = cmd.arg("--json").output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let rows: Vec<Value> = if stdout.trim().is_empty() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success() || stderr.contains(DECLINED),
                "{stderr}"
            );
            vec![]
        } else {
            serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
                panic!(
                    "{e}\nstdout: {stdout}\nstderr: {}",
                    String::from_utf8_lossy(&out.stderr)
                )
            })
        };
        let codes = rows
            .iter()
            .map(|row| row["code"].as_str().unwrap_or_default().to_owned())
            .collect();
        (out.status.success(), codes)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn accept(source: &str) {
    let (ok, codes) = Source::new(source).codes();
    assert!(ok && codes.is_empty(), "{source}\n{codes:?}");
}

/// The source is refused for any reason: a failed proof, or a form the checker declines.
fn refuse(source: &str) {
    let (ok, _) = Source::new(source).codes();
    assert!(!ok, "accepted {source}");
}

fn reject(source: &str) {
    let (ok, codes) = Source::new(source).codes();
    assert!(
        !ok && codes.iter().any(|code| code == REFINEMENT),
        "{source}\n{codes:?}"
    );
}

/// A program the contract pass cannot settle: no counterexample is reported.
fn decline(source: &str) {
    let (ok, codes) = Source::new(source).codes();
    assert!(
        !ok && !codes.iter().any(|code| code == REFINEMENT),
        "{source}\n{codes:?}"
    );
}

#[test]
fn native_proof_tool_checks_before_erasure() {
    use std::io::Write;
    use std::process::Stdio;

    const REJECTED: i32 = 1;
    // Bazel ships the native tool next to the compiler. Cargo runs that
    // supply the compiler alone build the same package from this checkout.
    // Both routes exercise real stdin/stdout, even with VESPER_CLI_WASM.
    let scratch = Source::new("");
    let name = format!("vesper-proof{}", std::env::consts::EXE_SUFFIX);
    let mut exe = support::vesper_path().with_file_name(&name);
    if !exe.is_file() {
        exe = scratch.dir.join(name);
        let build = support::vesper()
            .args(["build", "packages/vesper-tool-proof", "-o"])
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "{}{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        );
    }
    let check = |input: &str| {
        let mut child = Command::new(&exe)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    for source in ["", "fn yes() -> bool {true}\n"] {
        let output = check(source);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, source.as_bytes());
    }
    let source = "fn yes() -> bool\nensures result {true}\n";
    let verified = check(source);
    assert!(verified.status.success(), "{verified:?}");
    let erased = source.replace("ensures result", &" ".repeat("ensures result".len()));
    assert_eq!(verified.stdout, erased.as_bytes());
    let rejected = check(&source.replace("true", "false"));
    assert_eq!(rejected.status.code(), Some(REJECTED), "{rejected:?}");
    let diagnostic = String::from_utf8(rejected.stdout).unwrap();
    assert!(
        diagnostic.ends_with("proof obligation refuted"),
        "{diagnostic}"
    );
}

const BUMP: &str = "type Small = { v: u8 | v < 10 };
    fn bump(inout x: Small ~> { v: u8 | v == x + 1 }) { x = x + 1; }
    fn consume(x: { n: u8 | n == 5 }) -> u8 { x }
    fn main() -> u8 { let mut x: u8 = 4; bump(inout x); consume(x) }";

#[test]
fn scalar_subtyping_and_checked_postconditions() {
    accept(BUMP);
    // The body does not establish the postcondition.
    reject(&BUMP.replace("x = x + 1", "x = 1"));
    // The call's argument does not satisfy the precondition.
    reject(&BUMP.replace("u8 = 4", "u8 = 10"));
    // The value after the call is no longer the one the next call needs.
    reject(&BUMP.replace("consume(x)", "x = 4; consume(x)"));
    reject("fn f(x: {v: u8 | v == 255}) -> {n: u8 | n == x + 1} { 0 }");
    accept("fn f(x: {v: u8 | v == 255}) -> {n: u8 | n == x +% 1} { 0 }");
    accept("fn f(x: u8) -> { n: u8 | n == x +% 1 } { wrapping_add(x, 1) }");
}

#[test]
fn verified_aliases_retain_constraints_until_erasure() {
    const CHAIN: &str = "type Small = { n: u8 | n < 10 };
        type Count = Small;
        fn take(x: Count) -> Small { x }
        fn main() -> u8 { let n: Count = 9; take(n) }";
    accept(CHAIN);
    reject(&CHAIN.replace("Count = 9", "Count = 10"));
    reject(&CHAIN.replace("Small { x }", "Small { 10 }"));
    // A type variable of the same spelling cannot be treated as an alias
    // for u8 when the ordinary checker checks the function result.
    let shadow = "type Small = { n: u8 | n < 10 };
        fn wrong[Small](x: Small) -> u8 { x }
        fn bounded(x: Small) -> Small { x }";
    assert!(!Source::new(shadow).codes().0);
}

#[test]
fn affine_clock_restores_state_before_the_next_tick() {
    const DRIVER: &str = r#"
affine struct Ticket { value: u64 }
fn advance(sink ticket: Ticket) -> Ticket { Ticket { value: ticket.value +% 1 } }
fn count[k: clock](ticks: u64) -> u64 {
    let fixed = guarded_fix[k](
        Ticket { value: 40 },
        ticks,
        |sink prior: Later[k, Ticket]| advance(force_tick[k](sink prior)),
    );
    fixed.value
}
"#;
    for (ticks, expected) in [(0, "40"), (1, "41"), (2, "42")] {
        let text = format!("{DRIVER}pub fn main() -> u64 {{ count[u64]({ticks}) }}");
        let source = Source::new(&text);
        let (ok, codes) = source.codes();
        assert!(ok && codes.is_empty(), "{text}\n{codes:?}");
        let output = support::fixture_command(&source.dir)
            .arg("run")
            .arg(&source.path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), expected);
    }
}

#[test]
fn force_tick_checks_the_visible_parameters_clock() {
    const CLOCK_MISMATCH: &str = "E1598";
    let check = |body: &str| {
        Source::new(&format!(
            "fn read[k: clock, j: clock](v: Later[k, u64]) -> u64 {{ {body} }}
             pub fn main() -> u64 {{ 42 }}"
        ))
        .codes()
    };
    for body in ["force_tick[j](v)", "force_tick[j](sink v)"] {
        let (ok, codes) = check(body);
        assert!(
            !ok && codes.iter().any(|code| code == CLOCK_MISMATCH),
            "{body}: {codes:?}"
        );
    }
    for body in [
        "force_tick[k](v)",
        "let v = delay[j](42u64); force_tick[j](v)",
        "let f = |v: Later[j, u64]| force_tick[j](v); f(delay[j](42u64))",
    ] {
        let (ok, codes) = check(body);
        assert!(ok && codes.is_empty(), "{body}: {codes:?}");
    }
}

#[test]
fn postconditions_on_success_do_not_hide_overflow() {
    // The wrapping result is correct on every continuing path in all six
    // programs. Only the tighter bounds exclude every possible failure.
    for (source, bound, weaker) in [
        (
            "fn f(x: {n: u8 | n < 10}) -> {v: u8 | v == x +% 246} { x + 246 }",
            "< 10",
            "< 11",
        ),
        (
            "fn f(x: {n: u8 | n > 9}) -> {v: u8 | v == x -% 10} { x - 10 }",
            "> 9",
            "> 8",
        ),
        (
            "fn f(x: {n: u8 | n <= 85}) -> {v: u8 | v == x *% 3} { x * 3 }",
            "<= 85",
            "<= 86",
        ),
    ] {
        accept(source);
        let overflow = source.replace(bound, weaker);
        let (ok, codes) = Source::new(&overflow).codes();
        assert!(!ok && codes == [UNHANDLED_EFFECT], "{overflow}\n{codes:?}");
    }
}

#[test]
fn predicates_over_words_and_conditionals() {
    accept(
        "type Aligned = { n: u64 | (n & 63) == 0 && n > 0 };
        fn get(x: Aligned) -> { y: u64 | y != 0 } { x }
        fn main() -> u64 { let size: Aligned = 128; get(size) }",
    );
    accept("fn f(x: i8) -> { v: i8 | v >= 0 } { if x < 0 { 0 } else { x } }");
    reject("fn f(x: i8) -> { v: i8 | v >= 0 } { x }");
    accept("fn flip(x: u8) -> { n: u8 | n == ~x } { ~x }");
    accept(
        "fn safe(x: i8) -> { n: i8 | x == -128 || n == -x } {
        if x == -128 { 0 } else { wrapping_sub(0i8, x) }
    }",
    );
    reject("fn neg(x: i8) -> { n: i8 | n == -x } { wrapping_sub(0i8, x) }");
    accept("fn total(x: u8) -> { n: u8 | x == 0 || n == x / x } { 1 }");
    reject("fn partial(x: u8) -> { n: u8 | n == x / x } { 1 }");
}

const STATE: &str = "struct Cell { n: u8, tag: u16 }
    struct State { cell: Cell, sibling: u8 }
    fn advance(inout x: u8 ~> { n: u8 | n == x +% 1 }) { x = wrapping_add(x, 1); }
    fn update(inout s: State ~> { t: State |
        t.cell.n == s.cell.n +% 1 && t.sibling == s.sibling && t.cell.tag == s.cell.tag }) {
        advance(inout s.cell.n);
    }
    fn main() -> { n: u8 | n == 9 } {
        let mut s = State { cell: Cell { n: 4, tag: 7 }, sibling: 4 };
        let saved = s.cell.n;
        update(inout s);
        wrapping_add(s.cell.n, saved)
    }";

#[test]
fn strong_updates_replace_only_the_borrowed_subtree() {
    accept(STATE);
    // A write to a sibling field breaks the postcondition.
    reject(&STATE.replace(
        "advance(inout s.cell.n);",
        "advance(inout s.cell.n); s.cell.tag = 0;",
    ));
    reject(&STATE.replace(
        "advance(inout s.cell.n);",
        "advance(inout s.cell.n); s.sibling = s.cell.n;",
    ));
    // Replacing the whole cell after the call changes the result.
    reject(&STATE.replace(
        "update(inout s);",
        "update(inout s); s.cell = Cell { n: 4, tag: 7 };",
    ));
}

const ARRAY: &str = "fn set(inout xs: [u8; 2] ~> { v: [u8; 2] | v[0] == xs[0] && v[1] == 7 }) {
        xs[1] = 7;
    }
    fn main() -> { n: u8 | n == 11 } {
        let mut xs: [u8; 2] = [4, 5];
        set(inout xs);
        wrapping_add(xs[0], xs[1])
    }";

#[test]
fn array_strong_updates_preserve_siblings_and_snapshots() {
    accept(ARRAY);
    reject(&ARRAY.replace("xs[1] = 7;", "xs[0] = 7;"));
    reject(&ARRAY.replace("== 7", "== 8"));
}

#[test]
fn scalar_calls_obey_congruence_only_on_equal_reachable_inputs() {
    accept("fn mix(x: u32) -> u32 { x ^ 7 } fn f(x: u32) -> { v: bool | v } { mix(x) == mix(x) }");
    accept(
        "fn mix(x: u32) -> u32 { x ^ 7 } fn f(x: u32, y: u32) -> { v: bool | v } { if x == y { mix(x) == mix(y) } else { true } }",
    );
    reject(
        "fn mix(x: u32) -> u32 { x ^ 7 } fn f(x: u32, y: u32) -> { v: bool | v } { mix(x) == mix(y) }",
    );
    reject(
        "fn mix(x: u32) -> u32 { x ^ 7 } fn other(x: u32) -> u32 { x ^ 8 } fn f(x: u32) -> { v: bool | v } { mix(x) == other(x) }",
    );
    reject(
        "fn pair(x: u32, y: u32) -> u32 { x ^ y } fn f(x: u32, y: u32) -> { v: bool | v } { pair(x,y) == pair(x,x) }",
    );
    accept(
        "fn pair(x: u32, y: u32) -> u32 { x ^ y } fn f(x: u32, y: u32) -> { v: bool | v } { if x == y { pair(x,y) == pair(y,x) } else { true } }",
    );
    reject(
        "fn mix(x: u32) -> u32 { x ^ 7 } fn f(x: u32, y: u32) -> { v: bool | v } { if x == y { mix(x) == mix(y) } else { mix(x) == mix(y) } }",
    );
}

const NON_ZERO: &str = "fn pick(x: u64) -> Option[{ v: u64 | v != 0 }] {
        if x == 0 { return None; }
        Some(x)
    }
    fn main() -> u64 { match pick(7) { Some(n) => n, None => 0 } }";

#[test]
fn refined_scalars_inside_option() {
    accept(NON_ZERO);
    // Some(0) is reachable once the guard no longer excludes zero.
    reject(&NON_ZERO.replace("x == 0", "x == 1"));
    reject("fn pick() -> Option[{ v: u64 | v != 0 }] { Some(0) } fn main() -> u64 { 0 }");
    reject("fn pick(x: u64) -> Option[{ v: u64 | v != 0 }] { Some(x) } fn main() -> u64 { 0 }");
    accept("fn pick() -> Option[{ v: u64 | v != 0 }] { None } fn main() -> u64 { 0 }");
    // A present payload carries its predicate into the arm that binds it.
    let get = "fn get(o: Option[{ v: u64 | v != 0 }]) -> { n: u64 | n != 0 } {
        match o { Some(n) => n, None => 1 }
    }";
    accept(&format!("{get} fn main() -> u64 {{ get(Some(3)) }}"));
    accept(&format!("{get} fn main() -> u64 {{ get(None) }}"));
    reject(&format!("{get} fn main() -> u64 {{ get(Some(0)) }}"));
    reject(&get.replace("None => 1", "None => 0"));
    // `None` holds no payload, whatever the payload's type.
    accept("fn pick() -> Option[{ v: bool | v }] { None } fn main() -> u64 { 0 }");
    // Branches that hold only literals settle against the declared result.
    let branches = "fn pick(b: bool) -> Option[{ v: u64 | v != 0 }] {
        if b { Some(1) } else { None }
    } fn main() -> u64 { 0 }";
    accept(branches);
    reject(&branches.replace("Some(1)", "Some(0)"));
    // An option's predicate may name a parameter after it.
    accept(
        "fn get(o: Option[{ v: u8 | v == x }], x: u8) -> u8 {
            match o { Some(n) => n, None => x }
        } fn main() -> u64 { 0 }",
    );
    // A payload alias that names itself is declined, not followed forever.
    refuse(
        "type Loop = Option[Loop]; fn f(x: Loop) -> { v: u8 | v == 1 } { 1 } fn main() -> u64 { 0 }",
    );
}

#[test]
fn a_refinement_the_proof_does_not_cover_is_not_erased() {
    // Nor does a generic alias's option payload, whose uses are not resolved.
    refuse(
        "type Wrapped[T] = Option[{ v: T | v != 0 }];
        fn proof() -> { v: u8 | v == 1 } { 1 }
        fn main() -> u64 { let x: Wrapped[u8] = Some(0); 0 }",
    );
    // The struct field's predicate is not proved, so `proof` verifying must not drop it.
    refuse(
        "struct S { n: { v: u8 | v != 0 } }
        fn proof() -> { v: u8 | v == 1 } { 1 }
        fn main() -> u8 { let s = S { n: 0 }; s.n }",
    );
}

#[test]
fn refined_option_programs_run() {
    let source = Source::new(NON_ZERO);
    let out = support::vesper()
        .arg("run")
        .arg(&source.path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "7");
}

/// What `vesper run` prints for `source`, and whether it succeeded.
fn run(source: &str) -> (bool, String) {
    let source = Source::new(source);
    let out = support::vesper()
        .arg("run")
        .arg(&source.path)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).trim().to_owned(),
    )
}

/// The result `vesper run` prints for a contract program that holds.
const STATE_RESULT: &str = "9";
const ARRAY_RESULT: &str = "11";

#[test]
fn programs_with_contracts_run_once_the_proof_holds() {
    // The solver's proof erases the contracts, so the evaluator runs the
    // underlying program.
    assert_eq!(run(STATE), (true, STATE_RESULT.to_owned()));
    assert_eq!(run(ARRAY), (true, ARRAY_RESULT.to_owned()));
    // A program the proof rejects never runs.
    let (ok, stdout) = run(&ARRAY.replace("== 7", "== 8"));
    assert!(!ok && stdout.is_empty(), "{stdout}");
}

const COUNTING: &str = "fn count(c: { c: u64 | c <= 4 }) -> { r: u64 | r <= 4 } {
        let mut a: u64 = 0;
        for i in 0..c {
            a = a +% 1;
        }
        a
    }
    fn main() -> u64 { count(3) }";

#[test]
fn counting_loops_prove_from_an_inferred_invariant() {
    accept(COUNTING);
    accept(&COUNTING.replace("u64", "u8"));
    // Two locals that move together keep their own relation to the index.
    accept(
        "fn tally(n: { n: u64 | n <= 10 }) -> { r: u64 | r <= 10 } {
            let mut count: u64 = 0;
            let mut total: u64 = 0;
            for i in 0..n {
                count = count +% 1;
                total = total +% 1;
            }
            count
        }
        fn main() -> u64 { tally(7) }",
    );
    // A claim the loop does not support is never accepted, whatever the
    // invariant: the state after a loop holds more than the real executions,
    // so a counterexample there is not reported either.
    decline(&COUNTING.replace("r <= 4", "r <= 3"));
    decline(&COUNTING.replace("c <= 4", "c <= 5"));
    decline(&COUNTING.replace("a +% 1", "a +% 2"));
    decline(&COUNTING.replace("{ c: u64 | c <= 4 }", "u64"));
}

const INDEXED: &str = "fn need(v: { v: u64 | v < 4 }) -> { r: u64 | r < 4 } { v }
    fn walk(c: { c: u64 | c <= 4 }) -> u64 {
        let mut a: u64 = 0;
        for i in 0..c {
            a = need(i);
        }
        a
    }
    fn main() -> u64 { walk(2) }";

#[test]
fn loop_bodies_keep_their_own_obligations() {
    // The index stays below a bound of four, so the precondition holds.
    accept(INDEXED);
    decline(&INDEXED.replace("c <= 4", "c <= 5"));
    accept(
        "fn bump(x: { v: u64 | v <= 100 }) -> { r: u64 | r == x + 1 } { x +% 1 }
        fn climb(c: { c: u64 | c <= 4 }) -> { r: u64 | r <= 4 } {
            let mut a: u64 = 0;
            for i in 0..c {
                a = bump(a);
            }
            a
        }
        fn main() -> u64 { climb(4) }",
    );
}

const DESTINATION: &str = "fn bump(x: { v: u8 | v < 10 }) -> { r: u8 | r < 11 } { x +% 1 }
    fn fill(out slot: u8) { slot = 5; }
    fn main() -> u8 {
        let mut s: u8;
        fill(out s);
        bump(3) +% s
    }";

#[test]
fn local_destinations_beside_contract_calls() {
    accept(DESTINATION);
    // The destination holds whatever `fill` wrote, which the contract of
    // `bump` does not admit.
    reject(&DESTINATION.replace("bump(3)", "bump(s)"));
}
