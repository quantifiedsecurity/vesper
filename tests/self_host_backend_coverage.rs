//! SH4 lane 17 part 2 (#1291): the host side of native coverage in
//! `@vesper/backend-checks` (coverage.ves) against src/native_coverage.rs.
//!
//! Every case compiles a fuzz target with the real coverage
//! instrumentation, runs it on one argument vector and dumps what the host
//! computes from the run: `NativeCoverage::run`'s argument check and
//! outcome, `last_result`, fuel left, comparisons executed, and the plain
//! and shadow `feed_events`. The Vesper package gets the target's
//! signature, its comparison sites, the arguments, the wrapper's status and
//! every word of the buffer, and must print the same dump byte for byte.
//!
//! The targets are the native coverage fixtures, an inline module that
//! reaches every outcome, and every eligible function of the single-file
//! corpus programs with a `main`.
//!
//! - `BACKEND_COVERAGE_STRIDE=n` keeps every n-th corpus program.
//! - `CHECK_HARNESS_SPEED=1` times the optimized package in the ignored test.

#[path = "common/check_harness.rs"]
mod check_harness;

use check_harness::{
    Entry, Package, first_difference, for_each_main_case, quietly, repo, speed, time,
};
use std::collections::HashMap;
use std::hint::black_box;
use std::sync::OnceLock;
use std::time::Duration;
use vesper::ast::{Function, Pass};
use vesper::check::World;
use vesper::native_coverage::{
    CmpSite, DEFAULT_FUEL, FeedEvent, NativeCoverage, NativeOutcome, NativeParam, SiteOp,
};
use vesper_crucible::CmpKind;

/// The unoptimized JIT build of the package, as the verifier differential
/// runs (the IR optimizer is slow on the package; see
/// docs/parallel-results/self-host-backend-checks.md).
const JIT_OPT: bool = false;

/// The carriers a coverage target may take or return.
const SCALARS: [&str; 5] = ["i64", "u64", "u32", "u8", "bool"];

/// A fuel budget small enough that loops and deep recursion run out of it.
const SMALL_FUEL: u64 = 3;

/// Argument vectors drawn per fixture target, and per corpus target.
const FIXTURE_DRAWS: usize = 48;
const CORPUS_DRAWS: usize = 6;

/// Knuth's MMIX LCG, for reproducible argument draws.
const LCG_MULTIPLIER: u64 = 6_364_136_223_846_793_005;
const LCG_INCREMENT: u64 = 1_442_695_040_888_963_407;
/// The high bits of an LCG state are the well-mixed ones.
const LCG_SHIFT: u32 = 33;

/// Every outcome, carrier and comparison shape the host side handles.
const INLINE: &str = "fn below(x: i64) -> bool {
    x < 5
}

fn spin(n: u64) -> u64 eff [Fail[ArithOverflow]] {
    if n == 3 {
        spin(n) + 1
    } else {
        n
    }
}

fn ratio(a: i64, b: i64) -> i64 eff [Fail[ArithOverflow], Fail[RuntimeError]] {
    if a < b {
        b / a
    } else {
        a * b
    }
}

fn narrow(b: u8, on: bool, w: u32) -> u8 eff [Fail[ArithOverflow]] {
    if on {
        if w > 1000 {
            b + 200
        } else {
            b
        }
    } else {
        b - 1
    }
}

fn pick(n: u64) -> u64 {
    match n {
        0 => 10,
        1 => 11,
        2 => 12,
        3 => 13,
        4 => 14,
        _ => 0,
    }
}

fn signs(x: i64, y: u32) -> u32 {
    if x > 0 - 40 {
        if y < 7 {
            1
        } else {
            2
        }
    } else {
        3
    }
}

fn count(n: u64) -> u64 eff [Fail[ArithOverflow]] {
    let mut i: u64 = 0;
    let mut total: u64 = 0;
    loop {
        if i >= n {
            break;
        }
        total = total + i;
        i = i + 1;
    }
    total
}

fn quiet(x: i64) {
    let y = x;
}

fn main() -> i64 {
    7
}
";

/// Values the fixture draws pick from: small numbers, carrier bounds, the
/// fixtures' magic values and signed extremes (some out of range for the
/// narrow carriers, which exercises the argument check).
const POOL: [u64; 16] = [
    0,
    1,
    2,
    3,
    4,
    5,
    7,
    255,
    256,
    1_000_001,
    21_715_677,
    4_294_967_295,
    u64::MAX,
    (-41i64) as u64,
    (-81_000_003i64) as u64,
    i64::MIN as u64,
];

/// Values the corpus draws pick from: in range for every carrier but
/// `bool`, and small enough that loops over them stay short.
const SMALL_POOL: [u64; 6] = [0, 1, 2, 3, 7, 16];

fn package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-backend-checks"))
}

fn entry(optimize: bool) -> &'static Entry {
    static OPT: OnceLock<Entry> = OnceLock::new();
    static NOOPT: OnceLock<Entry> = OnceLock::new();
    let cell = if optimize { &OPT } else { &NOOPT };
    cell.get_or_init(|| package().entry("backend_coverage_feed", optimize))
}

fn replies() -> &'static Entry {
    static REPLIES: OnceLock<Entry> = OnceLock::new();
    REPLIES.get_or_init(|| package().entry("backend_coverage_replies", JIT_OPT))
}

fn checked(source: &str) -> Option<World> {
    let parsed = vesper::parser::parse(source);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let checked = vesper::check::check(&parsed.module);
    checked.diagnostics.is_empty().then_some(checked.world)
}

fn param_word(p: NativeParam) -> u64 {
    match p {
        NativeParam::I64 => 0,
        NativeParam::U64 => 1,
        NativeParam::U32 => 2,
        NativeParam::U8 => 3,
        NativeParam::Bool => 4,
    }
}

fn kind_word(k: CmpKind) -> u64 {
    match k {
        CmpKind::Eq => 0,
        CmpKind::Ne => 1,
        CmpKind::Lt => 2,
        CmpKind::Le => 3,
        CmpKind::Gt => 4,
        CmpKind::Ge => 5,
    }
}

/// `(op, cases)` of a site.
fn op_words(op: SiteOp) -> (u64, u64) {
    match op {
        SiteOp::Compare => (0, 0),
        SiteOp::Select => (1, 0),
        SiteOp::BranchTable { cases } => (2, u64::from(cases)),
    }
}

/// The `Fail[..]` instances of `target`, as `NativeCoverage` numbers them.
fn fails(world: &World, target: &str) -> Vec<String> {
    world.functions[target]
        .effects
        .instances
        .iter()
        .map(|e| {
            let args: Vec<String> = e.args.iter().map(ToString::to_string).collect();
            format!("{}[{}]", e.name, args.join(", "))
        })
        .collect()
}

/// The input words of `@vesper/backend-checks`'s string table and word
/// count (packages/vesper-backend-checks/src/input.ves).
#[derive(Default)]
struct Input {
    strings: Vec<String>,
    index: HashMap<String, u64>,
    words: Vec<u64>,
}

impl Input {
    fn new() -> Self {
        let mut input = Self::default();
        input.string("");
        input
    }
    fn string(&mut self, s: &str) -> u64 {
        if let Some(&i) = self.index.get(s) {
            return i;
        }
        let i = self.strings.len() as u64;
        self.strings.push(s.to_string());
        self.index.insert(s.to_string(), i);
        i
    }
    fn list(&mut self, words: &[u64]) {
        self.words.push(words.len() as u64);
        self.words.extend_from_slice(words);
    }
    fn finish(self) -> Vec<u8> {
        let mut out = Vec::new();
        let push = |out: &mut Vec<u8>, x: u64| out.extend_from_slice(&x.to_le_bytes());
        push(&mut out, self.strings.len() as u64);
        for s in &self.strings {
            push(&mut out, s.len() as u64);
            let mut bytes = s.as_bytes().to_vec();
            bytes.resize(s.len().div_ceil(8) * 8, 0);
            out.extend_from_slice(&bytes);
        }
        push(&mut out, self.words.len() as u64);
        for x in &self.words {
            push(&mut out, *x);
        }
        out
    }
}

/// One compiled target and what the input needs beyond the run.
struct Target {
    label: String,
    coverage: NativeCoverage,
    fails: Vec<String>,
}

impl Target {
    fn compile(label: &str, source: &str, world: &World, name: &str) -> Option<Self> {
        let coverage = NativeCoverage::compile(source, world, name).ok()?;
        Some(Self {
            label: format!("{label}::{name}"),
            coverage,
            fails: fails(world, name),
        })
    }

    /// Runs `args` and returns Rust's dump and the Vesper input.
    fn run(&mut self, args: &[u64]) -> (String, Vec<u8>) {
        let run = self.coverage.run(args);
        let status = match &run {
            Ok(NativeOutcome::Failed { effect }) => {
                1 + self.fails.iter().position(|f| f == effect).unwrap() as u64
            }
            _ => 0,
        };
        let input = self.input(args, status);
        let expected = [false, true].map(|shadow| self.wire_answer(&run, shadow));
        assert_eq!(
            replies().text(&input),
            expected.join("\n"),
            "coverage_run for {} args={args:?}",
            self.label
        );
        (self.rust_dump(run), input)
    }

    // Use the same ordered JSON objects and raw feed events as the Rust
    // compiler service. Compare bytes including the shadow label space.
    fn wire_answer(&self, run: &Result<NativeOutcome, String>, shadow: bool) -> String {
        use serde_json::json;
        let mut answer = match run {
            Err(error) => return json!({"run_error": error}).to_string(),
            Ok(NativeOutcome::Returned) => {
                let mut returned = json!({"outcome": "returned"});
                if let Some(result) = self.coverage.last_result() {
                    returned["result"] = json!(result);
                }
                returned
            }
            Ok(NativeOutcome::Failed { effect }) => json!({"outcome": "failed", "effect": effect}),
            Ok(NativeOutcome::Exhausted { stack }) => {
                json!({"outcome": "exhausted", "stack": stack})
            }
        };
        let feed = self
            .coverage
            .feed_events(shadow)
            .into_iter()
            .map(|event| match event {
                FeedEvent::Edge { slot, hits } => json!([slot, hits]),
                FeedEvent::Cmp {
                    site,
                    kind,
                    lhs,
                    rhs,
                } => json!([site, format!("{kind:?}"), lhs, rhs]),
            })
            .collect::<Vec<_>>();
        answer["feed"] = json!(feed);
        answer.to_string()
    }

    fn rust_dump(&self, run: Result<NativeOutcome, String>) -> String {
        let outcome = match run {
            Err(error) => return format!("error {error}\n"),
            Ok(NativeOutcome::Returned) => "returned".to_string(),
            Ok(NativeOutcome::Failed { effect }) => format!("failed {effect}"),
            Ok(NativeOutcome::Exhausted { stack }) => format!("exhausted stack={stack}"),
        };
        let c = &self.coverage;
        let mut out = format!("{outcome}\n");
        if c.result_type().is_some() {
            out += &format!("result {}\n", c.last_result().unwrap());
        }
        out += &format!(
            "fuel {}\ncompares {}\nfeed\n",
            c.buffer().fuel_left(),
            c.buffer().comparisons_executed()
        );
        feed_text(&mut out, &c.feed_events(false));
        out += "shadow\n";
        feed_text(&mut out, &c.feed_events(true));
        out
    }

    fn input(&self, args: &[u64], status: u64) -> Vec<u8> {
        let c = &self.coverage;
        let mut input = Input::new();
        let params: Vec<u64> = c.params().iter().map(|&p| param_word(p)).collect();
        input.list(&params);
        input
            .words
            .push(c.result_type().map_or(0, |r| param_word(r) + 1));
        let fails: Vec<u64> = self.fails.iter().map(|f| input.string(f)).collect();
        input.list(&fails);
        input.list(args);
        input.words.push(status);
        input.words.push(c.sites().len() as u64);
        for CmpSite {
            kind,
            signed,
            bits,
            op,
            ..
        } in c.sites()
        {
            let (op, cases) = op_words(*op);
            input.words.extend([
                kind_word(*kind),
                u64::from(*signed),
                u64::from(*bits),
                op,
                cases,
            ]);
        }
        input.list(&c.buffer().words());
        input.finish()
    }
}

fn feed_text(out: &mut String, events: &[FeedEvent]) {
    for event in events {
        match *event {
            FeedEvent::Edge { slot, hits } => *out += &format!("edge {slot} {hits}\n"),
            FeedEvent::Cmp {
                site,
                kind,
                lhs,
                rhs,
            } => *out += &format!("cmp {site} {kind:?} {lhs} {rhs}\n"),
        }
    }
}

/// Reproducible argument vectors over `pool` for `arity` parameters: the
/// all-zero vector, then `draws` draws.
fn vectors(arity: usize, pool: &[u64], draws: usize, seed: u64) -> Vec<Vec<u64>> {
    let mut state = seed;
    let mut next = || {
        state = state
            .wrapping_mul(LCG_MULTIPLIER)
            .wrapping_add(LCG_INCREMENT);
        pool[(state >> LCG_SHIFT) as usize % pool.len()]
    };
    let mut out = vec![vec![0; arity]];
    for _ in 0..draws {
        out.push((0..arity).map(|_| next()).collect());
    }
    out
}

/// Whether `NativeCoverage::compile` can take `f` (it checks the same and
/// more; this skips the obvious misses without compiling).
fn eligible(name: &str, f: &Function) -> bool {
    name != "main"
        && f.generics.is_empty()
        && f.body.is_some()
        && f.effects.tail.is_none()
        && f.effects.instances.iter().all(|e| e.name == "Fail")
        && f.params
            .iter()
            .all(|p| p.pass == Pass::In && SCALARS.contains(&p.ty.name()))
}

/// What the compared runs reached: outcomes and feed record shapes.
#[derive(Default)]
struct Reach {
    runs: usize,
    arg_errors: usize,
    returned: usize,
    failed: usize,
    exhausted: usize,
    zigzag: usize,
    tables: usize,
}

impl Reach {
    fn note(&mut self, dump: &str) {
        self.runs += 1;
        let first = dump.lines().next().unwrap_or("");
        match first.split(' ').next() {
            Some("error") => self.arg_errors += 1,
            Some("returned") => self.returned += 1,
            Some("failed") => self.failed += 1,
            Some("exhausted") => self.exhausted += 1,
            _ => {}
        }
        if dump.lines().any(zigzag_line) {
            self.zigzag += 1;
        }
        if dump.lines().any(case_line) {
            self.tables += 1;
        }
    }
}

/// A feed line of a zigzag record (site label with the top bit set).
fn zigzag_line(line: &str) -> bool {
    const ZIGZAG_SITE: u64 = 0x8000_0000;
    label(line).is_some_and(|site| site & ZIGZAG_SITE != 0)
}

/// A feed line of a per-case `br_table` record.
fn case_line(line: &str) -> bool {
    const CASE_SITE: u64 = 0x4000_0000;
    const ZIGZAG_SITE: u64 = 0x8000_0000;
    label(line).is_some_and(|site| site & CASE_SITE != 0 && site & ZIGZAG_SITE == 0)
}

fn label(line: &str) -> Option<u64> {
    line.strip_prefix("cmp ")?.split(' ').next()?.parse().ok()
}

/// Compares every vector on `target` under the default and the small fuel,
/// collecting differences.
fn compare(target: &mut Target, args: &[Vec<u64>], reach: &mut Reach, failures: &mut Vec<String>) {
    for fuel in [DEFAULT_FUEL, SMALL_FUEL] {
        target.coverage.set_fuel(fuel);
        for a in args {
            let (rust, input) = target.run(a);
            let ves = entry(JIT_OPT).text(&input);
            reach.note(&rust);
            if let Some(d) = first_difference(&rust, &ves) {
                failures.push(format!(
                    "{} fuel={fuel} args={a:?}: {d}\n--- rust\n{rust}--- vesper\n{ves}",
                    target.label
                ));
            }
        }
    }
}

fn report(name: &str, reach: &Reach, failures: &[String]) {
    eprintln!(
        "{name}: {} runs ({} argument errors, {} returned, {} failed, {} exhausted; {} with zigzag, {} with br_table cases), {} differ",
        reach.runs,
        reach.arg_errors,
        reach.returned,
        reach.failed,
        reach.exhausted,
        reach.zigzag,
        reach.tables,
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "{} of {} runs differ:\n{}",
        failures.len(),
        reach.runs,
        failures
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

fn fixture_targets() -> Vec<Target> {
    let magic =
        std::fs::read_to_string(repo().join("tests/fixtures/native_coverage/magic.ves")).unwrap();
    let mut targets = vec![];
    for (label, source) in [("magic.ves", magic.as_str()), ("inline", INLINE)] {
        let world = checked(source).unwrap_or_else(|| panic!("{label} does not check"));
        let mut names: Vec<&String> = world.functions.keys().collect();
        names.sort();
        for name in names {
            if !eligible(name, &world.functions[name]) {
                continue;
            }
            let target = Target::compile(label, source, &world, name)
                .unwrap_or_else(|| panic!("{label}::{name} does not compile with coverage"));
            targets.push(target);
        }
    }
    targets
}

#[test]
fn fixture_feeds_match_rust() {
    let mut reach = Reach::default();
    let mut failures = vec![];
    for (seed, mut target) in fixture_targets().into_iter().enumerate() {
        let arity = target.coverage.params().len();
        let mut args = vectors(arity, &POOL, FIXTURE_DRAWS, seed as u64);
        // The arity check, both ways.
        args.push(vec![0; arity + 1]);
        if arity > 0 {
            args.push(vec![0; arity - 1]);
        }
        compare(&mut target, &args, &mut reach, &mut failures);
    }
    report("fixtures", &reach, &failures);
    for (what, n) in [
        ("argument errors", reach.arg_errors),
        ("returns", reach.returned),
        ("failures", reach.failed),
        ("exhausted runs", reach.exhausted),
        ("zigzag records", reach.zigzag),
    ] {
        assert!(n > 0, "the fixtures reached no {what}");
    }
}

#[test]
fn unknown_wrapper_status_is_an_error() {
    let mut targets = fixture_targets();
    let target = targets
        .iter_mut()
        .find(|t| t.label == "inline::ratio")
        .unwrap();
    target.coverage.set_fuel(DEFAULT_FUEL);
    let (rust, _) = target.run(&[9, 3]);
    assert!(rust.starts_with("returned\n"), "{rust}");
    let past_last = target.fails.len() as u64 + 1;
    for (status, text) in [(past_last, "3"), (u64::MAX, "-1")] {
        let input = target.input(&[9, 3], status);
        let error = format!("native wrapper returned unknown status {text}");
        let line = serde_json::json!({"run_error": error}).to_string();
        assert_eq!(replies().text(&input), format!("{line}\n{line}"));
        let ves = entry(JIT_OPT).text(&input);
        assert_eq!(
            ves,
            format!("error native wrapper returned unknown status {text}\n")
        );
    }
}

#[test]
fn corpus_feeds_match_rust() {
    let stride = std::env::var("BACKEND_COVERAGE_STRIDE")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let mut reach = Reach::default();
    let mut failures = vec![];
    let mut programs = 0usize;
    let mut targets = 0usize;
    let mut position = 0usize;
    for_each_main_case(|case| {
        position += 1;
        if case.name.ends_with('/') || !(position - 1).is_multiple_of(stride) {
            return;
        }
        let Ok(source) = std::fs::read_to_string(repo().join(&case.name)) else {
            return;
        };
        programs += 1;
        let mut names: Vec<&String> = case.world.functions.keys().collect();
        names.sort();
        for name in names {
            if !eligible(name, &case.world.functions[name]) {
                continue;
            }
            let compiled = quietly(|| Target::compile(&case.name, &source, &case.world, name));
            let Some(mut target) = compiled else {
                continue;
            };
            targets += 1;
            let arity = target.coverage.params().len();
            let args = vectors(arity, &SMALL_POOL, CORPUS_DRAWS, targets as u64);
            compare(&mut target, &args, &mut reach, &mut failures);
        }
    });
    eprintln!("corpus: {programs} programs, {targets} coverage targets");
    report("corpus", &reach, &failures);
    assert!(targets > 0, "no corpus function compiled with coverage");
}

/// Repetitions of each side per buffer state in the timing.
const TIMING_REPEATS: usize = 64;

/// The optimized package on the fixtures. With `CHECK_HARNESS_SPEED=1` it
/// also times Rust's host side (both feeds and the dump) against the entry
/// (decode, dump, unpack) on each run's buffer, in ABBA order per run; the
/// run and the input encoding are outside both.
#[test]
#[ignore = "compiles the package optimized"]
fn optimized_package_agrees() {
    let (mut rust_time, mut ves_time, mut timed) = (Duration::ZERO, Duration::ZERO, 0);
    for (seed, mut target) in fixture_targets().into_iter().enumerate() {
        let arity = target.coverage.params().len();
        for a in vectors(arity, &POOL, FIXTURE_DRAWS, seed as u64) {
            let (rust, input) = target.run(&a);
            let ves = entry(true).text(&input);
            assert_eq!(first_difference(&rust, &ves), None, "{}", target.label);
            if !speed() || rust.starts_with("error") {
                continue;
            }
            let rust_side = |t: &Target| {
                time(|| {
                    for _ in 0..TIMING_REPEATS {
                        black_box(t.rust_dump(Ok(NativeOutcome::Returned)));
                    }
                })
            };
            let ves_side = || {
                time(|| {
                    for _ in 0..TIMING_REPEATS {
                        black_box(entry(true).text(&input));
                    }
                })
            };
            rust_time += rust_side(&target);
            ves_time += ves_side() + ves_side();
            rust_time += rust_side(&target);
            timed += 1;
        }
    }
    if timed > 0 {
        eprintln!(
            "coverage feed over {timed} runs: Rust {rust_time:?}, Vesper {ves_time:?}, {:.2}x",
            ves_time.as_secs_f64() / rust_time.as_secs_f64()
        );
    }
}
