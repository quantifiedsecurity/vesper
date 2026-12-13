//! Chapter 5 source judgments (resource grades, clocks and quotients) must run
//! before the ordinary effect and type passes.
use vesper::{check, parser};

fn checked(source: &str) -> check::Checked {
    let parsed = parser::parse(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "{source}: {:?}",
        parsed.diagnostics
    );
    check::check(&parsed.module)
}

fn accepts(source: &str) {
    let output = checked(source);
    assert!(
        output.diagnostics.is_empty(),
        "{source}: {:?}",
        output.diagnostics
    );
}

fn rejects(source: &str, code: &str) {
    let output = checked(source);
    assert!(
        output.diagnostics.iter().any(|d| d.code == code),
        "{source}: {:?}",
        output.diagnostics
    );
}

const CALLS: &str = "fn add(x: u64) -> u64 eff [Fuel @ <= 1, Stack @ <= 1] { x +% 1 }
pub fn main() -> u64 eff [Fuel @ <= 2, Stack @ <= 2] { add(add(40)) }";
const LOOP: &str = "pub fn main() -> u64 eff [Fuel @ <= 3, Stack @ <= 1] {
    let mut n: u64 = 39;
    for i in 0..3 { n = n +% 1; }
    n
}";
const EXACT: &str =
    "fn select(b: bool, x: u64) -> u64 eff [ConstTime @ exact] { if b { x +% 1 } else { x -% 1 } }
pub fn main() -> u64 { 42 }";
const CLOCK: &str = "fn delayed[k: clock](value: Later[k, u64]) -> Later[k, u64] { value }
pub fn main() -> u64 { 42 }";
const QUOTIENT: &str = "fn same(x: u8, y: u8) -> bool { x == y }
copy quotient Key = repr u8 modulo same {
    @respects pub fn read(in self) -> u8 { self.repr }
}
pub fn main() -> u64 { 42 }";

const SYMBOLIC: &str = r#"
fn repeat[T](in item: T, n: u32) -> u64 eff [Fuel @ <= n] {
    let mut total: u64 = 0;
    for i in 0..n { total = total +% 1; }
    total
}
fn pair(x: u32, y: u32) -> u64 eff [Fuel @ <= x + y + 1] {
    repeat(1, y) +% repeat(2, x)
}
pub fn main() -> u64 eff [Fuel @ <= 43] { pair(20, 22) }
"#;
const COUNTDOWN: &str = r#"
fn count(n: u32) -> u64 eff [Fuel @ <= 3 * n + 1, Stack @ <= n + 1] {
    if n == 0 { 0 } else { count(n -% 1) +% 1 }
}
pub fn main() -> u64 eff [Fuel @ <= 127, Stack @ <= 44] { count(42) }
"#;
const HANDLED: &str = r#"
effect Count { fn tick() -> u64; }
fn twice() -> u64 eff [Count @ <= 2] { Count::tick() +% Count::tick() }
pub fn main() -> u64 eff [Fuel @ <= 6] {
    handle Count in { twice() } with {
        return n => n +% 0,
        tick(k) => k(20 +% 1),
    }
}
"#;

#[test]
fn substitutes_symbolic_summaries_without_capture() {
    accepts(SYMBOLIC);
    rejects(&SYMBOLIC.replace("x + y + 1", "x + 1"), "E1594");
    rejects(&SYMBOLIC.replace("<= 43", "<= 42"), "E1594");
    rejects("fn f(n: u64) eff [Fuel @ <= n + 1] {}", "E1594");
    rejects("fn f(n: i32) eff [Fuel @ <= n] {}", "E1594");
    rejects("fn f(inout n: u32) eff [Fuel @ <= n] {}", "E1594");
    rejects(
        "fn f(n: u32) eff [Fuel @ <= n] { let n: u32 = 50; for i in 0..n { let x = i +% 1; } }",
        "E1594",
    );
    accepts("fn f(n: u8) eff [Fuel @ <= 255] { for i in 0..n { let x = i +% 1; } }");
    rejects(
        "fn f(n: u8) eff [Fuel @ <= 254] { for i in 0..n { let x = i +% 1; } }",
        "E1594",
    );
}

#[test]
fn countdown_checks_both_the_step_and_depth() {
    accepts(COUNTDOWN);
    rejects(
        &COUNTDOWN.replace("Stack @ <= 44", "Stack @ <= 43"),
        "E1594",
    );
    rejects(&COUNTDOWN.replace("3 * n", "2 * n"), "E1594");
    rejects(
        &COUNTDOWN.replace("Stack @ <= n + 1", "Stack @ <= n"),
        "E1594",
    );
    rejects(&COUNTDOWN.replace("n -% 1", "n"), "E1594");
    rejects(&COUNTDOWN.replace("n -% 1", "n -% 2"), "E1594");
    rejects(
        &COUNTDOWN.replace("count(n -% 1) +% 1", "count(n -% 1) +% count(n -% 1)"),
        "E1594",
    );
}

#[test]
fn handled_work_adds_each_clause_and_the_single_return() {
    accepts(HANDLED);
    rejects(&HANDLED.replace("<= 6", "<= 5"), "E1594");
    rejects(&HANDLED.replace("k(20 +% 1)", "k(19 +% 1 +% 1)"), "E1594");
    let peak = HANDLED.replace("Fuel", "Stack");
    accepts(&peak);
    rejects(&peak.replace("<= 6", "<= 5"), "E1594");
    let exact = HANDLED
        .replace("effect Count", "linear effect Count")
        .replace("<=", "==");
    accepts(&exact);
    rejects(&exact.replace("== 6", "== 5"), "E1594");
    rejects(&exact.replace("linear ", ""), "E1594");
    rejects(&exact.replace("== 2", "<= 2"), "E1594");
}

#[test]
fn adds_work_but_reuses_a_sibling_stack_frame() {
    accepts(CALLS);
    rejects(&CALLS.replace("Fuel @ <= 2", "Fuel @ <= 1"), "E1594");
    rejects(&CALLS.replace("Stack @ <= 2", "Stack @ <= 1"), "E1594");
    accepts(LOOP);
    rejects(&LOOP.replace("0..3", "0..4"), "E1594");
    rejects(
        "fn f() eff [Fuel @ <= 18446744073709551615 + 1] {}",
        "E1594",
    );
    rejects("fn f() eff [Fuel @ <= 1] { f(); }", "E1594");
    rejects("fn f() eff [Fuel @ <= unknown] {}", "E1594");
}

#[test]
fn lexical_grades_distinguish_operation_receivers() {
    let source = r#"
linear effect Ask { fn ask() -> u64; }
fn get() -> u64 eff [outer: Ask @ == 1, inner: Ask @ == 1] { outer.ask() +% inner.ask() }
pub fn main() -> u64 eff [Fuel @ <= 5] {
    handle outer: Ask in {
        handle inner: Ask in { get() } with {
            return n => n, ask(k) => k(1 +% 1),
        }
    } with { return n => n, ask(k) => k(39 +% 1), }
}
"#;
    accepts(source);
    rejects(&source.replace("inner.ask()", "outer.ask()"), "E1594");
    rejects(&source.replace("<= 5", "<= 4"), "E1594");
    rejects(
        &source.replace("outer.ask()", "{ let outer = 0; outer.ask() }"),
        "E1594",
    );
    accepts(&source.replace("{ get() }", "{ outer.ask() +% inner.ask() }"));
    let shadowed = source
        .replace("handle outer:", "let outer = 0; handle outer:")
        .replace("{ get() }", "{ outer.ask() +% inner.ask() }");
    rejects(&shadowed, "E1594");
}

#[test]
fn operation_counts_keep_the_underlying_effect() {
    let program = "effect Count { fn tick() -> u64; }
fn twice() -> u64 eff [Count @ <= 2] { Count::tick() +% Count::tick() }
pub fn main() -> u64 { handle Count in { twice() } with { return n => n, tick(k) => k(21), } }";
    accepts(program);
    rejects(&program.replace("<= 2", "<= 1"), "E1594");
    let checked = checked(program);
    assert_eq!(
        checked.world.functions["twice"].effects.instances[0].name,
        "Count"
    );
    assert_eq!(
        vesper::native::jit(&checked.world, "main")
            .unwrap()
            .to_string(),
        "42"
    );
}

#[test]
fn exact_contracts_require_equal_alternatives() {
    accepts(EXACT);
    accepts(&EXACT.replace("@ exact", "@ == 1"));
    rejects(&EXACT.replace("@ exact", "@ == 2"), "E1594");
    rejects(&EXACT.replace("x -% 1", "x"), "E1594");
    rejects(&EXACT.replace("@ exact", "@ <= 1"), "E1594");
}

#[test]
fn clock_identity_is_preserved_without_a_runtime_argument() {
    accepts(CLOCK);
    accepts("fn delayed[k: clock]() {}");
    let malformed = parser::parse("fn bad[k: clock](x: Later[k]) {}");
    assert!(malformed.diagnostics.iter().any(|d| d.code == "E0002"));
    for bad in [
        "fn bad[k: clock](f: copy fn(Later[j, u64]) -> u64) {}",
        "fn bad[k: clock](x: Later[k, u64]) { let y: Later[j, u64] = x; }",
        "fn bad[k: clock]() { let f = |x: Later[j, u64]| x; }",
    ] {
        rejects(bad, "E1598");
    }
    rejects(&CLOCK.replacen("Later[k", "Later[j", 1), "E1598");
    rejects(
        "linear struct Ticket {} fn f[k: clock](in t: Later[k, Ticket]) {}",
        "E1598",
    );
    let mismatch = checked("fn f[k: clock, j: clock](x: Later[k, u64]) -> Later[j, u64] { x }");
    assert!(!mismatch.diagnostics.is_empty());
}

const TICKS: &str = r#"
fn run[k: clock](initial: u64) -> u64 {
    let held: Later[k, u64] = delay[k](initial);
    let value = force_tick[k](held);
    guarded_fix[k](value, 2, |prior: Later[k, u64]| force_tick[k](prior) +% 1)
}
pub fn main() -> u64 { run[u64](40) }
"#;

#[test]
fn force_only_at_a_matching_runtime_tick() {
    accepts(TICKS);
    accepts(&format!(
        "fn inc(n: u64) -> u64 {{ wrapping_add(n, 1) }}\n{}",
        TICKS.replace("force_tick[k](prior) +% 1", "inc(force_tick[k](prior))")
    ));
    let cycle = format!(
        "fn step(n: u64) -> u64 {{ step(n) }}\n{}",
        TICKS.replace("force_tick[k](prior)", "step(force_tick[k](prior))")
    );
    let rejected = checked(&cycle);
    let diagnostic = &rejected.diagnostics[0];
    assert_eq!(diagnostic.code, "E1598");
    assert!(cycle[diagnostic.span.clone()].starts_with("guarded_fix[k]"));
    let program = checked(TICKS);
    assert_eq!(
        vesper::runtime::Runtime::new(&program.world)
            .run("main", vec![])
            .unwrap()
            .to_string(),
        "42"
    );
    rejects(&TICKS.replace("force_tick[k]", "force_tick[j]"), "E1598");
    rejects(
        &TICKS.replace("force_tick[k](prior)", "run[u64](0)"),
        "E1598",
    );
    rejects(
        "fn err[k: clock, j: clock](v: Later[k, u64]) -> u64 { force_tick[j](v) }\npub fn main() -> u64 { 42 }",
        "E1598",
    );
    rejects(
        "fn test[k: clock](value: Later[k,u64]) -> u64 { let ghost x: u64 = force_tick[k](value); 42 } pub fn main() -> u64 {42}",
        "E1598",
    );
    rejects(
        &format!(
            "effect Ask {{ fn ask() -> u64; }}\n{}",
            TICKS.replace("force_tick[k](prior)", "Ask::ask()")
        ),
        "E1598",
    );
    rejects(
        &TICKS
            .replace("initial: u64", "initial: u64, sink s: String")
            .replace("force_tick[k](prior)", "s.len()")
            .replace("run[u64](40)", "42"),
        "E1598",
    );
    accepts(
        "fn run[k: clock](sink x: String) -> u64 { let delayed: Later[k, String] = delay[k](sink x); let v: String = force_tick[k](sink delayed); v.len() }\npub fn main() -> u64 { 42 }",
    );
}

const MASKED: &str = r#"
fn same(x: u8, y: u8) -> bool { (x & 63) == (y & 63) }
copy quotient Key = repr u8 modulo same {
    @respects pub fn make(value: u8) -> Key { Key { repr: value } }
    @respects pub fn read(in self) -> u8 { self.repr & 63 }
    @respects pub fn advance(inout self) { self.repr = self.repr +% 1; }
}
pub fn main() -> u64 {
    let mut key = Key::make(105);
    key.advance();
    widen_u64(key.read())
}
"#;

#[test]
fn quotient_checks_projection_and_post_state() {
    accepts(MASKED);
    let checked_program = checked(MASKED);
    let mut evaluator = vesper::runtime::Runtime::new(&checked_program.world);
    assert_eq!(evaluator.run("main", vec![]).unwrap().to_string(), "42");
    rejects(
        &MASKED.replace("self.repr & 63", "self.repr & 127"),
        "E1598",
    );
    rejects(&MASKED.replace("y & 63", "y & 31"), "E1598");
    rejects(&MASKED.replace("63", "42"), "E1598");
    rejects(&MASKED.replace("self.repr +% 1", "self.repr >> 1"), "E1598");
    let residue = MASKED.replace("& 63", "% 64");
    accepts(&residue);
    rejects(
        &residue.replace("self.repr % 64", "self.repr % 65"),
        "E1598",
    );
}

#[test]
fn quotient_checks_the_relation_and_the_observer() {
    accepts(QUOTIENT);
    let program = "fn same(x: u8, y: u8) -> bool { x == y }
copy quotient Key = repr u8 modulo same {
    @respects pub fn make(value: u8) -> Key { Key { repr: value } }
    @respects pub fn read(in self) -> u8 { self.repr }
}
pub fn main() -> u64 { let key = Key::make(42); widen_u64(key.read()) }";
    accepts(program);
    let checked_program = checked(program);
    let mut evaluator = vesper::runtime::Runtime::new(&checked_program.world);
    assert_eq!(evaluator.run("main", vec![]).unwrap().to_string(), "42");
    rejects(&QUOTIENT.replace("@respects ", ""), "E1598");
    rejects(&QUOTIENT.replace("x == y", "x < y"), "E1598");
    rejects(&QUOTIENT.replace("x == y", "true"), "E1598");
    accepts(&QUOTIENT.replace("x == y", "true").replace("self.repr", "0"));
    rejects(
        &format!("{QUOTIENT} fn leak(in key: Key) -> u8 {{ key.repr }}"),
        "E1598",
    );
    rejects(
        &program.replace("Key::make(42)", "Key { repr: 42 }"),
        "E1598",
    );
}
