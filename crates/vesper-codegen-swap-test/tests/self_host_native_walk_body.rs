//! Part 6a of the native walk (#2094, lane 11 of #1509): whole scalar
//! function bodies emitted from Vesper through the `body` hook of the
//! codegen swap point (src/codegen_swap.rs), compared with the Rust walk
//! per function (CLIF text), as object bytes and as JIT runs.
//!
//! The Vesper side has two halves:
//!
//! - `codegen_scalar_body_plan` (@vesper/codegen-scalar, `body.ves`) reads
//!   the program as Place IR words with the checker's world and, for each
//!   function part 6a covers, writes every builder call
//!   `Codegen::ir_graph_at` makes for its body: blocks, locals, value
//!   registers, block parameters, the lowering order with its seals, and
//!   each instruction and terminator.
//! - `body_hook` (@vesper/codegen-scalar-emit, `body.ves`) emits those
//!   calls over the lent builder.
//!
//! The glue here ([`body`]) only joins them: it plans the lent program
//! once, looks the function up by name and passes its words with the
//! optimizer flag, the status flag and the parameter variables the entry
//! block bound. The Rust walk asks only for a plain frame, and compares
//! both optimizer settings: since part 6c the unoptimized path, which
//! keeps every local in a stack slot, is emitted from Vesper too.
//! `CODEGEN_SCALAR_STEP=n` compares every n-th corpus world (default 4).
#[path = "../../../tests/common/aggregate_facts.rs"]
mod aggregate_facts;
#[path = "../../../tests/common/check_harness.rs"]
mod check_harness;
#[path = "../../../tests/common/check_words.rs"]
mod check_words;
#[path = "../../../tests/common/foreign_facts.rs"]
mod foreign_facts;
#[path = "../../../tests/common/handler_facts.rs"]
mod handler_facts;
#[path = "../../../tests/common/ir_words.rs"]
mod ir_words;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use vesper::codegen_swap::{self, CodegenHooks, Lent};
use vesper::ir::Program;
use vesper::native::WordFunction;
use vesper_codegen_swap_test::*;

/// `body_hook`'s answer when it emitted the body (`HANDLED` in
/// @vesper/codegen-scalar-emit).
const HANDLED: u64 = 1;
/// `body_hook`'s answer to words that are not a body plan.
const BODY_ERROR: u64 = 2;

/// The plan entry and the hook, compiled once with no hook in effect.
struct Vesper {
    plan: check_harness::Entry,
    hook: WordFunction,
}

fn vesper() -> &'static Vesper {
    static V: OnceLock<Vesper> = OnceLock::new();
    V.get_or_init(|| {
        codegen_swap::with_hooks(CodegenHooks::default(), || {
            let package = check_harness::Package::load("packages/vesper-codegen-scalar");
            let checked = foreign_package(
                &check_harness::repo(),
                "packages/vesper-codegen-scalar/emit",
            );
            Vesper {
                plan: package.entry("codegen_scalar_body_plan", true),
                hook: hook_function(&checked, "body_hook"),
            }
        })
    })
}

/// One program's body plans, by function name, for one optimizer
/// setting.
struct Plan {
    key: ((usize, usize, usize), bool),
    bodies: HashMap<String, Vec<u64>>,
}

thread_local! {
    static PLAN: RefCell<Option<Plan>> = const { RefCell::new(None) };
    /// The functions emitted from Vesper on this thread: unlike
    /// `EMITTED`, tests running beside it do not add to it.
    static EMITTED_HERE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The bodies declined on this thread for a call the walk does not make directly.
    static CALL_DECLINED_HERE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The names of the functions emitted from Vesper on this thread.
    static EMITTED_NAMES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The names of the functions emitted from Vesper on this thread's
    /// optimize path.
    static EMITTED_OPTIMIZED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Whether this thread's plans read the pool rows Stage 2 makes
    /// (`ir_words::program_input_made`) instead of the walk's.
    static MADE_POOLS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Functions emitted from Vesper, and functions the Rust walk kept
/// (unplanned).
static EMITTED: AtomicU64 = AtomicU64::new(0);
static UNPLANNED: AtomicU64 = AtomicU64::new(0);
/// Of the functions emitted from Vesper, those with direct calls (part
/// 6b), and their calls; and the bodies the hook declined for a call the
/// walk does not make directly.
static WITH_CALLS: AtomicU64 = AtomicU64::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);
static CALL_DECLINED: AtomicU64 = AtomicU64::new(0);
/// Of the functions emitted from Vesper, those that return a struct or
/// tuple through the result pointer (#2411).
static SRET: AtomicU64 = AtomicU64::new(0);
/// Of the functions emitted from Vesper, those that build their result in
/// a local buffer and return its words in registers (#2581).
static REGISTER_RESULT: AtomicU64 = AtomicU64::new(0);
/// Of the functions emitted from Vesper, those with an `inout` scalar
/// parameter stored through its address (#2563).
static POINTERS: AtomicU64 = AtomicU64::new(0);

/// Identifies a lent program for the cache: its address, function count
/// and instruction count (a later compile may reuse the address).
fn program_key(p: &Program) -> (usize, usize, usize) {
    let insts = p
        .functions
        .values()
        .flat_map(|f| f.blocks.iter())
        .map(|b| b.instructions.len())
        .sum();
    (std::ptr::from_ref(p) as usize, p.functions.len(), insts)
}

fn plan_of(world: &vesper::check::World, program: &Program, optimize: bool) -> Plan {
    let key = (program_key(program), optimize);
    let mut bodies = HashMap::new();
    // A program the format cannot encode stays on the Rust walk. The
    // optimize path plans its graphs with small enums kept as words
    // (`aggregates::scalar_enums`, #2581), which the facts let the planner
    // rewrite.
    let encoded = if MADE_POOLS.with(std::cell::Cell::get) {
        ir_words::program_input_made(world, program)
    } else {
        ir_words::program_input(world, program)
    };
    if let Some((mut input, _)) = encoded {
        // What each handler's expression holds (#2657), before the
        // optimize path's enum facts.
        input.extend(handler_facts::facts(world, program));
        // The foreign operations it calls (#2751), from the library plan
        // the compile installed.
        let foreign_target = body_target();
        input.extend(foreign_facts::facts(world, program, foreign_target));
        input.extend(aggregate_facts::body_facts(world, program, optimize));
        let names: Vec<&String> = program.functions.keys().collect();
        let words = vesper().plan.words(&input);
        let mut rest = &words[..];
        while let [fi, n, tail @ ..] = rest {
            let n = *n as usize;
            assert!(
                tail.len() >= n,
                "a body plan of {n} words, {} left",
                tail.len()
            );
            bodies.insert(names[*fi as usize].clone(), tail[..n].to_vec());
            rest = &tail[n..];
        }
        assert!(rest.is_empty(), "a body plan's trailing words: {rest:?}");
    }
    Plan { key, bodies }
}

/// The `body` hook: the function's body plan, emitted by `body_hook` over
/// the lent builder.
fn body(lent: &mut Lent<'_, '_>) -> Result<bool, String> {
    if lent.op != codegen_swap::body::FUNCTION {
        return Ok(false);
    }
    // A generic instance (#2715) is planned from its own program, made
    // for this request only (so its plan is not cached).
    let instance = codegen_swap::body_instance();
    let words = match &instance {
        Some((program, name)) => plan_of(lent.world, program, lent.optimize)
            .bodies
            .remove(name),
        None => PLAN.with(|cell| {
            let mut cell = cell.borrow_mut();
            let key = (program_key(lent.program), lent.optimize);
            if cell.as_ref().is_none_or(|p| p.key != key) {
                *cell = Some(plan_of(lent.world, lent.program, lent.optimize));
            }
            let plan = cell.as_ref().expect("just planned");
            plan.bodies.get(lent.site.function).cloned()
        }),
    };
    let Some(words) = words else {
        UNPLANNED.fetch_add(1, Ordering::Relaxed);
        return Ok(false);
    };
    // `[status, source locations, n, n parameter variables, m, m callees]`
    // from the walk, forwarded after the optimizer flag.
    let (callees, sret, _) =
        codegen_swap::body::layout(lent.args).ok_or("a body request without its callees")?;
    let mut args = vec![u64::from(lent.optimize)];
    args.extend_from_slice(lent.args);
    args.extend(words);
    let hook = &vesper().hook;
    let (answer, crossing) = vesper_cranelift_sys::lend_with_readonly_data(
        kind(lent),
        lent.builder,
        &mut *lent.module,
        lent.readonly_data,
        lent.trampolines,
        codegen_swap::body::FUNCTION,
        &args,
        |call| {
            // SAFETY: the hook takes one word, the lent call's address,
            // which is live for the whole call.
            unsafe { hook.call(&[call]) }
        },
    );
    let answer = answer?;
    let function = lent.site.function;
    if let Some(e) = crossing.error {
        return Err(format!("body hook ({function}): {e}"));
    }
    if crossing.unreturned {
        return Err(format!("body hook ({function}) kept a lent handle"));
    }
    match answer {
        HANDLED => {
            EMITTED.fetch_add(1, Ordering::Relaxed);
            EMITTED_HERE.with(|n| n.set(n.get() + 1));
            EMITTED_NAMES.with(|n| n.borrow_mut().push(function.to_string()));
            if lent.optimize {
                EMITTED_OPTIMIZED.with(|n| n.borrow_mut().push(function.to_string()));
            }
            if instance.is_some() {
                INSTANCES.fetch_add(1, Ordering::Relaxed);
            }
            if sret != codegen_swap::body::NO_VALUE {
                if sret >> codegen_swap::body::RESULT_WORDS_SHIFT == 0 {
                    SRET.fetch_add(1, Ordering::Relaxed);
                } else {
                    REGISTER_RESULT.fetch_add(1, Ordering::Relaxed);
                }
            }
            if codegen_swap::body::pointers(lent.args)
                .is_some_and(|p| p.iter().any(|a| *a != codegen_swap::body::NO_VALUE))
            {
                POINTERS.fetch_add(1, Ordering::Relaxed);
            }
            if !callees.is_empty() {
                WITH_CALLS.fetch_add(1, Ordering::Relaxed);
                CALLS.fetch_add(callees.len() as u64, Ordering::Relaxed);
            }
            Ok(true)
        }
        0 if callees.contains(&codegen_swap::body::NO_CALLEE) => {
            CALL_DECLINED.fetch_add(1, Ordering::Relaxed);
            CALL_DECLINED_HERE.with(|n| n.set(n.get() + 1));
            Ok(false)
        }
        BODY_ERROR => Err(format!(
            "body hook ({function}): the plan's words do not read"
        )),
        _ => Ok(false),
    }
}

fn hooks() -> CodegenHooks {
    CodegenHooks {
        body: Some(body),
        ..CodegenHooks::default()
    }
}

fn step() -> usize {
    std::env::var("CODEGEN_SCALAR_STEP")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(4)
}

/// Runs `f` on a thread with the CLI's deep stack (the deepest corpus
/// worlds overflow a test thread's 2 MiB in debug builds).
fn big_stack<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn_scoped(s, f)
            .expect("spawn a compile thread")
            .join()
            .unwrap_or_else(|e| std::panic::resume_unwind(e))
    })
}

/// Whether to JIT-run `case`: every fourth world whose `main` has no
/// effects and no parameters (lane 1's sampling).
fn runs(index: usize, case: &check_harness::Case) -> bool {
    let f = &case.world.functions["main"];
    index.is_multiple_of(4)
        && f.params.is_empty()
        && f.effects.instances.is_empty()
        && f.effects.tail.is_none()
}

/// Compares `world` optimize on and off, with fresh plans.
fn both(name: &str, world: &vesper::check::World, run: bool) -> Diff {
    let mut total = Diff::default();
    for optimize in [true, false] {
        PLAN.with(|p| *p.borrow_mut() = None);
        total.add(compare(name, world, "main", hooks(), optimize, run));
    }
    total
}

/// 0 CLIF differences, byte-identical objects and equal runs over the
/// corpus with whole scalar bodies emitted from Vesper.
#[test]
fn vesper_scalar_bodies_match_the_rust_walk() {
    big_stack(|| {
        let counters = [
            &EMITTED,
            &UNPLANNED,
            &WITH_CALLS,
            &CALLS,
            &CALL_DECLINED,
            &SRET,
            &REGISTER_RESULT,
            &POINTERS,
        ];
        let before = counters.map(|c| c.load(Ordering::Relaxed));
        let worlds: Vec<_> = check_harness::corpus()
            .iter()
            .filter(|c| c.world.functions.contains_key("main"))
            .step_by(step())
            .collect();
        let mut total = Diff::default();
        for (i, case) in worlds.iter().enumerate() {
            total.add(both(&case.name, &case.world, runs(i, case)));
        }
        let after = counters.map(|c| c.load(Ordering::Relaxed));
        let [
            emitted,
            unplanned,
            with_calls,
            calls,
            call_declined,
            sret,
            registers,
            pointers,
        ] = [0, 1, 2, 3, 4, 5, 6, 7].map(|i| after[i] - before[i]);
        eprintln!(
            "native walk bodies: {}; {emitted} functions emitted from Vesper \
             ({with_calls} with {calls} direct calls, {sret} with a struct result, \
             {registers} returning it in registers, {pointers} with inout scalars), \
             {unplanned} left to Rust, {call_declined} declined for a call",
            total.summary()
        );
        assert!(total.worlds > 0, "no corpus world compiled");
        assert!(emitted > 0, "the body hook never emitted");
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Scalar functions the corpus may sample thinly: a narrow local written
/// in one branch, a loop carrying a `bool` and a word, a float local and a
/// `Never` value flowing to a join (`unreachable` arms). None has effects,
/// so each is a plain frame.
const SCALARS: &str = "
fn pick(c: bool, x: u8) -> u8 {
    let mut y: u8 = x;
    if c {
        y = x & 15;
    }
    y
}
fn flip(a: u32, b: u32) -> u32 {
    let mut s: u32 = a;
    let mut go: bool = true;
    loop {
        if !go {
            break;
        }
        s = s ^ b;
        go = s != a;
    }
    s | (a & 3)
}
fn choose(c: bool, x: f64) -> f64 {
    let mut y: f64 = 0.5;
    if c {
        y = x;
    }
    y
}
fn sign(x: i16) -> i16 {
    if x < 0 {
        -1
    } else if x == 0 {
        0
    } else {
        1
    }
}
fn main() -> i64 {
    let f: i64 = if choose(true, 2.0) > 1.0 { 64 } else { 0 };
    widen_i64(pick(true, 200)) ^ widen_i64(pick(false, 7)) ^ widen_i64(flip(5, 9))
        ^ widen_i64(sign(-4)) ^ f
}
";

#[test]
fn vesper_scalar_bodies_match_across_blocks() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= 4,
            "only {emitted} of the scalar functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Direct calls (part 6b): scalar callees called with narrow, `bool` and
/// float arguments, from branches, loops and other callers, and a call
/// the walk does not make directly (an effectful callee, inlined), which
/// keeps its caller in Rust.
const CALLS_SOURCE: &str = "
effect Tick {
    fn tick() -> i64;
}
fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}
fn digits(x: u8, odd: bool) -> u8 {
    if x < 10 {
        if odd {
            x | 1
        } else {
            x
        }
    } else {
        digits(x / 10, !odd)
    }
}
fn shrink(x: f64) -> f64 {
    if x < 1.0 {
        x
    } else {
        shrink(x * 0.5)
    }
}
fn gcd_sum(n: u64) -> u64 {
    let mut s: u64 = 0;
    let mut i: u64 = 1;
    loop {
        if i > n {
            break;
        }
        s = wrapping_add(s, gcd(i, 12));
        i = wrapping_add(i, 1);
    }
    s
}
fn pick(c: bool, x: u8) -> u8 {
    if c {
        digits(x, true)
    } else {
        digits(x, false)
    }
}
fn small(x: f64) -> f64 {
    shrink(shrink(x))
}
fn ticks() -> i64 eff [Tick] {
    wrapping_add(Tick::tick(), 1)
}
fn counted() -> i64 {
    handle Tick in { ticks() } with {
        return v => v,
        tick(k) => k(41),
    }
}
fn main() -> i64 {
    let h: i64 = if small(80.0) < 1.0 { 64 } else { 0 };
    wrapping_i64(gcd_sum(30)) ^ widen_i64(pick(true, 200)) ^ widen_i64(pick(false, 77)) ^ h
        ^ counted()
}
";

#[test]
fn vesper_bodies_with_direct_calls_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(CALLS_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the calls program does not build: {e}");
        }
        let counters = [&EMITTED, &WITH_CALLS, &CALLS];
        let before = counters.map(|c| c.load(Ordering::Relaxed));
        let total = both("calls", &checked.world, true);
        let after = counters.map(|c| c.load(Ordering::Relaxed));
        let [emitted, with_calls, calls] = [0, 1, 2].map(|i| after[i] - before[i]);
        eprintln!(
            "calls: {}; {emitted} functions emitted from Vesper, {with_calls} with \
             {calls} direct calls",
            total.summary()
        );
        assert!(
            with_calls >= 4,
            "only {with_calls} functions with calls came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6c scalar features: f32/f64 constants, unary/binary float ops and
/// intrinsics, float<->int conversions, bit builtins, compound local writes,
/// early `return` (`Op::Exit`), and scalar `match`.
const SCALARS_6C: &str = "
fn float_ops(a: f32, b: f32) -> f64 {
    let mut x: f32 = 1.5;
    x += a;
    x -= b;
    x *= 2.0;
    let y: f64 = widen_f64(-x);
    let m: f64 = fma(y, 0.5, min(abs(y), max(floor(y), ceil(y))));
    let rem32: f32 = x % 0.75;
    let r: f64 = round(trunc(m) + 0.25) + widen_f64(rem32) + y % 1.5;
    let bits: u64 = to_bits_f64(r);
    from_bits_f64(bits)
}
fn bit_ops(x: u32, y: u32) -> i64 {
    let mut acc: u32 = x;
    acc = acc & 65535;
    acc = acc | y;
    acc = acc ^ wrapping_shl_u32(y, 3);
    let c: u32 = leading_zeros_u32(acc) ^ trailing_zeros_u32(acc) ^ count_ones_u32(acc);
    let b: u32 = bit_xor(bit_or(bit_and(acc, 255), c), wrapping_shr_u32(acc, 2));
    widen_i64(b)
}
fn classify(n: i64) -> i64 {
    if n < 0 {
        return -10;
    }
    match n {
        0 => 1,
        1 => 2,
        7 => 99,
        other => other ^ 3,
    }
}
fn main() -> i64 {
    let f: f64 = float_ops(2.25, 0.75);
    let i: i64 = saturating_i64(f);
    let b: i64 = bit_ops(17, 5);
    let c: i64 = classify(7) ^ classify(-2) ^ classify(4);
    i ^ b ^ c
}
";

#[test]
fn vesper_scalar_bodies_part_6c() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6C);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6c scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6c", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6c: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= 8,
            "all 4 part 6c functions x 2 builds should come from Vesper, got {emitted}"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6d: erased capability-only effect rows (`ConstTime`, `Realtime`,
/// `DetFloat`) and 128-bit integer (`i128` / `u128`) scalar bodies.
const SCALARS_6D: &str = "
fn ct_mix(a: u64, b: u64) -> u64 eff [ConstTime] {
    (a ^ b) | (a & 255)
}
fn rt_step(x: i64) -> i64 eff [Realtime] {
    wrapping_add(x, 7)
}
fn df_add(a: f64, b: f64) -> f64 eff [DetFloat] {
    a + b
}
fn wide_arith(a: i128, b: i128) -> i128 {
    let mut s: i128 = wrapping_add(a, b);
    s = wrapping_sub(s, wrapping_mul(a, 3));
    let n: i128 = ~s;
    let m: i128 = wrapping_neg_i128(n);
    let sh: i128 = wrapping_shr_i128(m, 2);
    if sh < a || sh >= b {
        sh ^ a
    } else {
        sh | b
    }
}
fn wide_bits_and_match(x: u128, y: u128) -> u64 {
    let z: u128 = wrapping_shl_u128(x & y, 5) ^ wrapping_shr_u128(x | y, 3);
    let c: u32 = leading_zeros_u128(z) ^ trailing_zeros_u128(z) ^ count_ones_u128(z);
    let tag: u64 = match z {
        0 => 11,
        1 => 22,
        _ => 33,
    };
    wrapping_u64(z) ^ widen_u64(c) ^ tag
}
fn wide_saturation(a: i128, b: i128, u: u128, v: u128) -> u64 {
    wrapping_u64((a +| b) -| b) ^ wrapping_u64((u +| v) -| v)
}
fn main() -> i64 {
    let a: i128 = widen_i128(rt_step(19));
    let b: i128 = widen_i128(wrapping_i64(ct_mix(13, 29)));
    let w: i128 = wide_arith(a, b);
    let u: u64 = wide_bits_and_match(widen_u128(100), widen_u128(200));
    let f: i64 = saturating_i64(df_add(1.5, 2.5));
    let sat = wide_saturation(a, b, widen_u128(100), widen_u128(200));
    wrapping_i64(w) ^ wrapping_i64(u) ^ f ^ wrapping_i64(sat)
}
";

#[test]
fn vesper_scalar_bodies_part_6d() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6D);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6d scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        EMITTED_NAMES.with(|names| names.borrow_mut().clear());
        EMITTED_OPTIMIZED.with(|names| names.borrow_mut().clear());
        let total = both("scalars_6d", &checked.world, true);
        let saturation_count = |names: Vec<String>| {
            names
                .iter()
                .filter(|name| *name == "wide_saturation")
                .count()
        };
        let all_saturation = saturation_count(EMITTED_NAMES.with(|names| names.take()));
        let optimized_saturation = saturation_count(EMITTED_OPTIMIZED.with(|names| names.take()));
        assert!(optimized_saturation > 0 && all_saturation > optimized_saturation);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6d: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 5 } else { 10 };
        assert!(
            emitted >= min_emitted,
            "part 6d functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6e: `i128` / `u128` multi-function calls, bitwise/wrapping ops, and
/// wide bit builtins (`leading_zeros_u128`, `trailing_zeros_u128`,
/// `count_ones_u128`, `wrapping_shl_u128`, `wrapping_shr_u128`).
const SCALARS_6E: &str = "
fn wide_compound(a: u64, b: u64) -> u128 {
    let mut acc: u128 = widen_u128(a) & 1023;
    let step: u128 = (widen_u128(b) & 63) | 1;
    acc = wrapping_add(acc, step);
    acc = wrapping_sub(acc, 1);
    acc = wrapping_mul(acc, 3);
    acc ^ step
}
fn main() -> i64 {
    let x: u128 = wide_compound(17, 29);
    wrapping_i64(wrapping_u64(x))
}
";

#[test]
fn vesper_scalar_bodies_part_6e() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6E);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6e scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6e", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6e: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 2 } else { 4 };
        assert!(
            emitted >= min_emitted,
            "part 6e functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Checked 128-bit arithmetic as `@vesper/run::wide::checked_wide` writes it.
const SCALARS_WIDE_CHECKED: &str = "
const B_ADD: u8 = 1;
const B_SUB: u8 = 2;
const B_MUL: u8 = 3;
const B_DIV: u8 = 4;
const B_REM: u8 = 5;
const F_OK: u8 = 0;
const F_OVERFLOW: u8 = 1;
const F_DIV_ZERO: u8 = 2;
fn signed_arith(op: u8, a: i128, b: i128) -> Option[i128] {
    handle Fail[ArithOverflow] in {
        Option::Some(
            if op == B_ADD {
                a + b
            } else if op == B_SUB {
                a - b
            } else {
                a * b
            }
        )
    } with {
        return value => value,
        raise(e, resume) => Option::None,
    }
}

fn unsigned_arith(op: u8, a: u128, b: u128) -> Option[u128] {
    handle Fail[ArithOverflow] in {
        Option::Some(
            if op == B_ADD {
                a + b
            } else if op == B_SUB {
                a - b
            } else {
                a * b
            }
        )
    } with {
        return value => value,
        raise(e, resume) => Option::None,
    }
}

fn signed_div_rem(op: u8, a: i128, b: i128) -> Option[i128] {
    handle Fail[RuntimeError] in {
        handle Fail[ArithOverflow] in {
            Option::Some(if op == B_DIV { a / b } else { a % b })
        } with {
            return value => value,
            raise(e, resume) => Option::None,
        }
    } with {
        return value => value,
        raise(e, resume) => Option::None,
    }
}

fn unsigned_div_rem(op: u8, a: u128, b: u128) -> Option[u128] {
    handle Fail[RuntimeError] in {
        Option::Some(if op == B_DIV { a / b } else { a % b })
    } with {
        return value => value,
        raise(e, resume) => Option::None,
    }
}

fn checked_wide(signed: bool, op: u8, a: u128, b: u128, inout failure: u8) -> u128 {
    let divides = op == B_DIV || op == B_REM;
    if divides && b == 0 {
        failure = F_DIV_ZERO;
        return 0;
    }
    let mut ok = false;
    let mut result: u128 = 0;
    if signed {
        let x = signed_of(a);
        let y = signed_of(b);
        let minus_one: i128 = wrapping_sub(0, 1);
        let outcome = if op == B_REM && y == minus_one {
            // MIN % -1 is 0, as for every signed kind.
            Option::Some(0)
        } else if divides {
            signed_div_rem(op, x, y)
        } else {
            signed_arith(op, x, y)
        };
        match outcome {
            Option::Some(value) => {
                ok = true;
                result = pattern_of_i128(value);
            }
            Option::None => {}
        }
    } else {
        let outcome = if divides {
            unsigned_div_rem(op, a, b)
        } else {
            unsigned_arith(op, a, b)
        };
        match outcome {
            Option::Some(value) => {
                ok = true;
                result = value;
            }
            Option::None => {}
        }
    }
    if !ok {
        failure = F_OVERFLOW;
        return 0;
    }
    result
}

fn signed_of(pattern: u128) -> i128 {
    wrapping_i128(pattern)
}

fn pattern_of_i128(n: i128) -> u128 {
    wrapping_u128(n)
}
fn main() -> i64 {
    let mut f: u8 = 0;
    let r = checked_wide(true, B_ADD, widen_u128(5), widen_u128(7), inout f);
    let s = checked_wide(false, B_MUL, widen_u128(5), widen_u128(7), inout f);
    let d = checked_wide(true, B_DIV, widen_u128(35), widen_u128(7), inout f);
    wrapping_i64(wrapping_u64(r ^ s ^ d)) ^ widen_i64(f)
}
";

#[test]
fn vesper_wide_checked_arithmetic_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_WIDE_CHECKED);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the wide checked program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("wide_checked", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "wide_checked: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Checked `narrow_k`, saturating `as|` casts and `replace(inout field, value)`
/// of a struct field, the operations the generator frames' slots use: the
/// bounds tests and the argument copy the Rust walk emits (#5782).
const SCALARS_RANGE_CASTS: &str = "
copy enum Mode {
    A,
    B,
}

struct Holder {
    count: u64,
    slot: Option[Mode],
}

fn take_slot(inout holder: Holder) -> Option[Mode] {
    replace(inout holder.slot, Option::None)
}

fn shrink(signed: i64) -> i8 eff [Fail[ArithOverflow]] {
    narrow_i8(signed)
}

fn shrink_unsigned(unsigned: u64) -> i64 eff [Fail[ArithOverflow]] {
    narrow_i64(unsigned)
}

fn clamp(signed: i64, unsigned: u64) -> u64 {
    let low = signed as| i8;
    let high = unsigned as| u8;
    wrapping_add(widen_u64(high), wrapping_u64(widen_i64(low)))
}

fn main() -> u64 {
    let mut holder = Holder { count: 1, slot: Option::Some(Mode::B) };
    let old = take_slot(inout holder);
    let first = handle Fail[ArithOverflow] in { shrink(5) } with {
        return item => Option::Some(item),
        raise(_, _) => Option::None,
    };
    let second = handle Fail[ArithOverflow] in { shrink_unsigned(7) } with {
        return item => Option::Some(item),
        raise(_, _) => Option::None,
    };
    let kept = match (old, first, second) {
        (Option::Some(Mode::B), Option::Some(5), Option::Some(7)) => 1,
        _ => 0,
    };
    wrapping_add(clamp(300, 70000), kept)
}
";

#[test]
fn vesper_range_casts_and_struct_replace_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_RANGE_CASTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the range cast program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("range_casts", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "range_casts: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert!(emitted > 0, "the body hook never emitted");
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// The evaluator's wide pattern table: `ChunkSeq[u128]` push, `try_get` and
/// 128-bit rotations by a 128-bit count (hybrid_run `wide_val`/`wide_pattern`).
const SCALARS_WIDE_TABLE: &str = "
struct Machine {
    wides: ChunkSeq[u128],
    count: u64,
}
fn wide_val(inout machine: Machine, pattern: u128) -> u64 {
    let index = machine.wides.len();
    machine.wides.push(pattern);
    index
}
fn wide_pattern(in machine: Machine, index: u64) -> u128 {
    match machine.wides.try_get(index) {
        Option::Some(pattern) => pattern,
        Option::None => 0,
    }
}
fn rotate_wide(left: bool, a: u128, amount: u128) -> u128 {
    if left {
        rotate_left(a, amount)
    } else {
        rotate_right(a, amount)
    }
}
fn main() -> i64 {
    let mut m = Machine { wides: ChunkSeq::new[u128](), count: 0 };
    let i = wide_val(inout m, widen_u128(5));
    let j = wide_val(inout m, rotate_wide(true, widen_u128(9), widen_u128(3)));
    let a = wide_pattern(in m, i);
    let b = wide_pattern(in m, j);
    let c = wide_pattern(in m, 7);
    wrapping_i64(wrapping_u64(a ^ b ^ c))
}
";

#[test]
fn vesper_wide_pattern_table_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_WIDE_TABLE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the wide table program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("wide_table", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "wide_table: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6f: range-proven signed `%` (`IEX_SREM`), `bit_shr` (`BIT_INTR_SHR`),
/// and call-form bitwise/wide-convert builtins.
const SCALARS_6F: &str = "
fn signed_rem(x: i64) -> i64 {
    if x > -1000 && x < 1000 {
        (x % 7) ^ (x / 7)
    } else {
        0
    }
}
fn shift_right_ops(u: u32, s: i32) -> i64 {
    let a: u32 = bit_shr(u, 2);
    let b: i32 = bit_shr(s, 3);
    widen_i64(a) ^ widen_i64(b)
}
fn main() -> i64 {
    signed_rem(-45) ^ signed_rem(89) ^ shift_right_ops(255, -64)
}
";

#[test]
fn vesper_scalar_bodies_part_6f() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6F);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6f scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6f", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6f: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 2 } else { 4 };
        assert!(
            emitted >= min_emitted,
            "part 6f functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6g: range-proven unsigned `/` (`IEX_UDIV`) and `%` (`IEX_UREM`),
/// `widen_u64`, and `bool` `match` arms.
const SCALARS_6G: &str = "
fn unsigned_div_rem(x: u32, y: u64) -> u64 {
    let q32: u32 = x / 7;
    let r32: u32 = x % 7;
    let q64: u64 = y / 13;
    let r64: u64 = y % 13;
    widen_u64(q32) ^ widen_u64(r32) ^ q64 ^ r64
}
fn bool_pick(c: bool, x: i64) -> i64 {
    if c {
        x ^ 15
    } else {
        x ^ 240
    }
}
fn main() -> i64 {
    let u: u64 = unsigned_div_rem(100, 1000);
    bool_pick(u > 50, wrapping_i64(u))
}
";

#[test]
fn vesper_scalar_bodies_part_6g() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6G);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6g scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6g", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6g: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 2 } else { 4 };
        assert!(
            emitted >= min_emitted,
            "part 6g functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6h: narrow 1-word integer conversions (`u8`/`i8`/`u16`/`i16`/`u32`/`i32`
/// <-> `i64`/`u64`) and wrapping arithmetic (`wrapping_add`/`sub`/`mul`).
const SCALARS_6H: &str = "
fn narrow_converts(x: i64) -> i64 {
    let a: u8 = wrapping_u8(x);
    let b: i8 = wrapping_i8(x);
    let c: u16 = wrapping_u16(x);
    let d: i16 = wrapping_i16(x);
    let e: u32 = wrapping_u32(x);
    let f: i32 = wrapping_i32(x);
    widen_i64(a) ^ widen_i64(b) ^ widen_i64(c) ^ widen_i64(d) ^ widen_i64(e) ^ widen_i64(f)
}
fn wrap_chain(a: i64, b: i64) -> i64 {
    let s: i64 = wrapping_add(a, b);
    let d: i64 = wrapping_sub(s, wrapping_mul(a, 5));
    wrapping_add(d, narrow_converts(d))
}
fn main() -> i64 {
    wrap_chain(123456, -789)
}
";

#[test]
fn vesper_scalar_bodies_part_6h() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6H);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6h scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6h", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6h: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 2 } else { 4 };
        assert!(
            emitted >= min_emitted,
            "part 6h functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6i: `f32`/`f64` `match` arms, `f32` bitcasts/nearest/fma/min/max,
/// narrow saturating float-to-int conversions, `f64` `/=`, and 1-word shifts.
const SCALARS_6I: &str = "
fn f64_div_and_shifts(x: f64, u: u32, s: i32) -> i64 {
    let mut y: f64 = x;
    y /= 2.0;
    let n: f32 = nearest_f32(y);
    let sat: u64 = saturating_u64(y);
    let sh: i64 = widen_i64(u << 2) ^ widen_i64(u >> 1) ^ widen_i64(s >> 2);
    wrapping_i64(sat) ^ widen_i64(to_bits_f32(n)) ^ sh
}
fn main() -> i64 {
    f64_div_and_shifts(5.0, 17, -64)
}
";

#[test]
fn vesper_scalar_bodies_part_6i() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6I);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6i scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6i", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6i: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 2 } else { 4 };
        assert!(
            emitted >= min_emitted,
            "part 6i functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6j: narrow `u8`/`i8`/`u16`/`i16`/`u32`/`i32` wrapping arithmetic and
/// bit builtins across both optimized and unoptimized builds.
const SCALARS_6J: &str = "
fn narrow_wrap_and_bits(a: u8, b: u16, c: i16) -> i64 {
    let x: u8 = wrapping_add(a, 200);
    let y: u16 = wrapping_mul(b, 300);
    let z: i16 = wrapping_sub(c, 500);
    let n: i16 = wrapping_neg_i16(z);
    let b8: u32 = leading_zeros_u8(x) ^ trailing_zeros_u8(x) ^ count_ones_u8(x);
    let b16: u32 = leading_zeros_u16(y) ^ trailing_zeros_u16(y) ^ count_ones_u16(y);
    widen_i64(x) ^ widen_i64(y) ^ widen_i64(n) ^ widen_i64(b8) ^ widen_i64(b16)
}
fn main() -> i64 {
    narrow_wrap_and_bits(77, 1234, -321)
}
";

#[test]
fn vesper_scalar_bodies_part_6j() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6J);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6j scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6j", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6j: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 4 } else { 8 };
        assert!(
            emitted >= min_emitted,
            "part 6j functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Failure records (#2425): `fail_only` functions, which take a trailing
/// failure-record pointer (and, optimized, return a status word): checked
/// arithmetic on narrow and word kinds raising `ArithOverflow`, partial `/`
/// and `%` raising `RuntimeError`, and calls of other `fail_only` functions
/// (one or two instances, an enum or an `i64` error), whose failures are
/// raised again. Explicit `Fail::raise` (`guard`, `code`) is covered by
/// `vesper_explicit_raises_match`.
const FAILS: &str = "
enum Oops {
    Small,
    Big,
}
fn add_checked(a: i64, b: i64) -> i64 eff [Fail[ArithOverflow]] {
    a + b
}
fn narrow_mul(a: u8, b: u8) -> u8 eff [Fail[ArithOverflow]] {
    a * b
}
fn guard(x: i64) -> i64 eff [Fail[Oops]] {
    if x < 0 {
        Fail::raise(Oops::Small);
    }
    if x > 100 {
        Fail::raise(Oops::Big);
    }
    wrapping_mul(x, 2)
}
fn both(x: i64, y: i64) -> i64 eff [Fail[Oops], Fail[ArithOverflow]] {
    let g: i64 = guard(x);
    add_checked(g, y)
}
fn mixed(a: u64, b: u32, c: i32, d: i8) -> u64 eff [Fail[ArithOverflow]] {
    let s: u64 = a + widen_u64(b);
    let t: u64 = s * 3 - a;
    let u: i32 = c - 7;
    let v: i8 = d * 2;
    let w: u32 = b + 1;
    t ^ wrapping_u64(widen_i64(u)) ^ wrapping_u64(widen_i64(v)) ^ widen_u64(w)
}
fn divide(a: i64, b: i64, c: u32, d: u32) -> i64 eff [Fail[RuntimeError], Fail[ArithOverflow]] {
    let q: i64 = a / b;
    let r: i64 = a % b;
    let s: u32 = c / d;
    let t: u32 = c % d;
    q ^ r ^ widen_i64(s) ^ widen_i64(t) ^ (q * r)
}
fn code(x: i64) -> i64 eff [Fail[i64]] {
    if x > 9 {
        Fail::raise(x);
    }
    wrapping_add(x, 1)
}
fn chain(x: i64) -> i64 eff [Fail[i64], Fail[ArithOverflow]] {
    let a: i64 = code(x);
    let b: i64 = code(a + 1);
    a * b
}
fn relay(x: i64, y: i64) -> i64 eff [Fail[Oops], Fail[ArithOverflow]] {
    let p: i64 = both(x, y);
    let q: i64 = guard(p);
    p + q
}
fn spin(n: u64) -> u64 eff [Fail[ArithOverflow]] {
    let mut s: u64 = 0;
    let mut i: u64 = 0;
    loop {
        if i >= n {
            break;
        }
        s = s + i * i;
        i = i + 1;
    }
    s
}
fn divide_or(b: i64) -> i64 eff [Fail[ArithOverflow]] {
    handle Fail[RuntimeError] in {
        divide(100, b, 50, 3)
    } with {
        return value => value,
        raise(error, resume) => 77,
    }
}
fn chain_or(x: i64) -> i64 eff [Fail[ArithOverflow]] {
    handle Fail[i64] in {
        chain(x)
    } with {
        return value => value,
        raise(error, resume) => error * 100,
    }
}
fn main() -> i64 {
    handle Fail[ArithOverflow] in {
        handle Fail[Oops] in {
            both(3, 4) ^ widen_i64(narrow_mul(3, 5)) ^ both(-1, 2) ^ relay(5, 6)
                ^ wrapping_i64(mixed(10, 20, 30, 4)) ^ wrapping_i64(spin(50))
                ^ chain_or(4) ^ chain_or(9) ^ divide_or(7) ^ divide_or(0)
        } with {
            return value => value,
            raise(error, resume) => match error {
                Oops::Small => 1000,
                Oops::Big => 2000,
            },
        }
    } with {
        return value => value,
        raise(overflow, resume) => -1,
    }
}
";

#[test]
fn vesper_fail_record_bodies_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FAILS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("fails", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "fails: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // add_checked, narrow_mul, both, mixed, divide, chain, relay and
        // spin, in both builds (and again for the JIT runs off-cross).
        let min_emitted = if cross() { 16 } else { 32 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} failure-record functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `Fail` handlers (#2657): a handled call to a fallible callee, checked
/// arithmetic raising to a handler in the same function, clauses that
/// capture parameters and locals, handlers in sequence and nested, a raise
/// that passes an inner handler of another type, and an error bound in
/// the `raise` clause.
const HANDLERS: &str = "
fn bump(x: u8) -> u8 eff [Fail[ArithOverflow]] {
    x + 200
}
fn guarded(x: u8) -> u8 {
    handle Fail[ArithOverflow] in {
        bump(x)
    } with {
        return v => v,
        raise(_, _) => 0,
    }
}
fn local(x: u64) -> u64 {
    handle Fail[ArithOverflow] in {
        x * x * x
    } with {
        return v => wrapping_add(v, 1),
        raise(_, _) => 7,
    }
}
fn scaled(x: i64, k: i64) -> i64 {
    let base = wrapping_mul(k, 2);
    handle Fail[ArithOverflow] in {
        x * k + base
    } with {
        return v => wrapping_mul(v, k),
        raise(error, _) => base,
    }
}
fn nested(x: i64) -> i64 {
    handle Fail[RuntimeError] in {
        let y = handle Fail[ArithOverflow] in {
            x * 4611686018427387904
        } with {
            return v => v,
            raise(_, _) => 5,
        };
        handle Fail[ArithOverflow] in {
            y * 3
        } with {
            return v => wrapping_add(v, 1),
            raise(_, _) => -1,
        }
    } with {
        return v => v,
        raise(_, _) => -2,
    }
}
fn crossing(x: i64) -> i64 {
    handle Fail[ArithOverflow] in {
        handle Fail[RuntimeError] in {
            x * 4611686018427387904 / x
        } with {
            return v => v,
            raise(_, _) => 5,
        }
    } with {
        return v => v,
        raise(_, _) => -1,
    }
}
fn main() -> i64 {
    crossing(0) ^ crossing(1) ^ crossing(4) ^ widen_i64(guarded(10)) ^ widen_i64(guarded(100)) ^ wrapping_i64(local(5)) ^ scaled(2, 3)
        ^ scaled(4611686018427387904, 3) ^ nested(0) ^ nested(1) ^ nested(200)
}
";

#[test]
fn vesper_fail_handlers_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(HANDLERS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("handlers", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "handlers: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // bump, guarded, local, scaled, nested, crossing and main, in both
        // builds (and again for the JIT runs off-cross).
        let min_emitted = if cross() { 14 } else { 28 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} handler functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Handlers of effects other than `Fail` (#6683): a stateful handler whose
/// clause resumes in tail position, a resumption that is not the clause's
/// tail (its return point saved and the selector restored), a stateful
/// handler of that kind, a handler of several operations with `sink`
/// arguments, a bool result, an outer handler's operation performed by an
/// inner clause, and captured locals.
const EFFECT_HANDLERS: &str = "
linear effect Counter {
    fn next() -> i64;
}
linear effect Ask {
    fn ask(sink a: i64) -> i64;
}
linear effect Tick {
    fn tick() -> i64;
}
linear effect Log {
    fn put(sink x: i64) -> i64;
    fn get() -> i64;
}
linear effect Flag {
    fn flip() -> bool;
}
linear effect Outer {
    fn pull() -> i64;
}
linear effect Inner {
    fn inn() -> i64;
}
fn counted() -> i64 {
    handle Fail[ArithOverflow] in {
        handle Counter state counter = 0 in {
            Counter::next() + Counter::next()
        } with {
            return (value, counter) => value + counter,
            next(counter, resume) => resume(counter, wrapping_add(counter, 1)),
        }
    } with {
        return value => value,
        raise(overflow, resume) => -1,
    }
}
fn asked() -> i64 {
    handle Ask in {
        wrapping_add(Ask::ask(1), Ask::ask(2))
    } with {
        return v => v,
        ask(a, resume) => {
            let x = resume(wrapping_mul(a, 10));
            wrapping_add(x, 1)
        },
    }
}
fn ticks(n: i64) -> i64 {
    handle Tick state s = n in {
        wrapping_add(wrapping_add(Tick::tick(), Tick::tick()), Tick::tick())
    } with {
        return (v, s) => wrapping_add(v, s),
        tick(s, resume) => {
            let r = resume(s, wrapping_add(s, 2));
            wrapping_add(r, 1)
        },
    }
}
fn logged() -> i64 {
    handle Log state total = 10 in {
        let a = Log::put(5);
        let b = Log::get();
        wrapping_add(Log::put(wrapping_add(a, b)), 1)
    } with {
        return (value, total) => wrapping_add(wrapping_mul(value, 100), total),
        put(x, total, resume) => resume(x, wrapping_add(total, x)),
        get(total, resume) => resume(total, wrapping_add(total, 0)),
    }
}
fn flagged() -> i64 {
    handle Flag in {
        if Flag::flip() { 5 } else { 6 }
    } with {
        return v => v,
        flip(resume) => resume(true),
    }
}
fn layered() -> i64 {
    handle Outer in {
        handle Inner in {
            wrapping_add(Inner::inn(), Outer::pull())
        } with {
            return v => wrapping_add(v, 1000),
            inn(resume) => resume(wrapping_mul(Outer::pull(), 2)),
        }
    } with {
        return v => v,
        pull(resume) => resume(3),
    }
}
fn captured(base: i64, extra: i64) -> i64 {
    handle Ask in {
        wrapping_add(Ask::ask(base), base)
    } with {
        return v => wrapping_add(v, extra),
        ask(a, resume) => resume(wrapping_add(a, extra)),
    }
}
fn main() -> i64 {
    counted() ^ asked() ^ ticks(4) ^ ticks(9) ^ logged() ^ flagged() ^ layered() ^ captured(40, 2)
}
";

#[test]
fn vesper_effect_handlers_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(EFFECT_HANDLERS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("effect_handlers", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "effect handlers: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // counted, asked, ticks, flagged, layered, captured and main, in both
        // builds (and again for the JIT runs off-cross).
        let min_emitted = if cross() { 14 } else { 28 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} effect handler functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Explicit `Fail::raise` (#2657): payload-free enum, one-word integer and
/// enum-with-payload errors raised through the failure record (the
/// diagnostics port's `add`), a struct error, and raises to a handler in
/// the same function.
const RAISES: &str = "
copy enum Oops {
    Small,
    Big,
}
copy enum Res {
    Source,
    Lines,
}
copy enum Failure {
    Limits,
    Budget(Res),
    Wide { at: u64, len: u64 },
}
copy struct Range {
    lo: i64,
    hi: i64,
}
fn guard(x: i64) -> i64 eff [Fail[Oops]] {
    if x < 0 {
        Fail::raise(Oops::Small);
    }
    if x > 100 {
        Fail::raise(Oops::Big);
    }
    wrapping_mul(x, 2)
}
fn code(x: i64) -> i64 eff [Fail[i64]] {
    if x > 9 {
        Fail::raise(x);
    }
    wrapping_add(x, 1)
}
fn add(a: u64, b: u64, r: Res) -> u64 eff [Fail[Failure]] {
    if a > wrapping_sub(18446744073709551615, b) {
        Fail::raise(Failure::Budget(r));
    }
    wrapping_add(a, b)
}
fn span(at: u64, len: u64) -> u64 eff [Fail[Failure]] {
    if len == 0 {
        Fail::raise(Failure::Limits);
    }
    if at > 1000 {
        Fail::raise(Failure::Wide { at: at, len: len });
    }
    wrapping_add(at, len)
}
fn ordered(lo: i64, hi: i64) -> i64 eff [Fail[Range]] {
    if lo > hi {
        Fail::raise(Range { lo: lo, hi: hi });
    }
    wrapping_sub(hi, lo)
}
fn caught(x: i64) -> i64 {
    handle Fail[Oops] in {
        if x < 0 {
            Fail::raise(Oops::Small);
        }
        wrapping_add(x, 3)
    } with {
        return v => v,
        raise(_, _) => -7,
    }
}
fn caught_code(x: i64) -> i64 {
    handle Fail[i64] in {
        if x > 5 {
            Fail::raise(wrapping_mul(x, 10));
        }
        x
    } with {
        return v => v,
        raise(e, _) => wrapping_add(e, 1),
    }
}
fn main() -> i64 {
    let g = handle Fail[Oops] in { guard(-1) ^ guard(5) } with { return v => v, raise(_, _) => 11 };
    let c = handle Fail[i64] in { code(3) ^ code(12) } with { return v => v, raise(e, _) => e };
    let a = handle Fail[Failure] in { wrapping_i64(add(1, 2, Res::Lines) ^ add(18446744073709551615, 2, Res::Source)) } with {
        return v => v,
        raise(_, _) => 13,
    };
    let s = handle Fail[Failure] in { wrapping_i64(span(1, 2) ^ span(2000, 1)) } with {
        return v => v,
        raise(_, _) => 17,
    };
    let o = handle Fail[Range] in { ordered(1, 5) ^ ordered(5, 1) } with { return v => v, raise(_, _) => 19 };
    g ^ c ^ a ^ s ^ o ^ caught(-1) ^ caught(4) ^ caught_code(2) ^ caught_code(9)
}
";

#[test]
fn vesper_explicit_raises_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(RAISES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("raises", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "raises: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // guard, code, add, span, ordered, caught and caught_code, in both
        // builds (and again for the JIT runs off-cross).
        let min_emitted = if cross() { 14 } else { 28 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} raising functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Constant tables (#2789): a module constant of literals read at run time
/// (`TABLE[i]`) is a pointer to read-only data (`Codegen::constant_table`),
/// and each element read one bounds check that traps, or raises
/// `IndexOutOfBounds` where the checker recorded a possible failure, then
/// one load. `whole` returns a fresh copy of a table, and `copied` reads an
/// element of a local's copy in place. The walk's `index_below` elides the
/// check of an index it can bound: a literal or a mask by one of the same
/// block (`fixed`, `masked`) has none from Vesper too, while a local's
/// constant (`local_const`) stays with the walk. A narrow element (`small`)
/// is narrowed once for the index and again where it leaves the function,
/// as the walk does.
const TABLES: &str = "
const TABLE: [u64; 4] = [3, 5, 9, 17];
const FLAGS: [bool; 3] = [true, false, true];
const REALS: [f64; 2] = [1.5, 2.25];
const SMALL: [u8; 3] = [1, 2, 3];
const LO: [u64; 3] = [9, 32, 133];
const HI: [u64; 3] = [13, 32, 133];
fn look(i: u64) -> u64 {
    if i < 4 { TABLE[i] } else { 0 }
}
fn look_raise(i: u64) -> u64 eff [Fail[RuntimeError]] {
    TABLE[i]
}
fn flag(i: u64) -> bool {
    if i < 3 { FLAGS[i] } else { false }
}
fn real(i: u64) -> f64 {
    if i < 2 { REALS[i] } else { 0.0 }
}
fn whole() -> [u64; 4] {
    TABLE
}
fn search(c: u64) -> u64 {
    let mut lo: u64 = 0;
    let mut hi: u64 = 4;
    loop {
        if lo >= hi {
            break;
        }
        let mid = wrapping_add(lo, wrapping_sub(hi, lo) >> 1);
        let first = if mid < 4 { TABLE[mid] } else { 0 };
        if first <= c {
            lo = wrapping_add(mid, 1);
        } else {
            hi = mid;
        }
    }
    lo
}
fn in_runs(c: u64) -> bool {
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        let lo = if i < 3 { LO[i] } else { 0 };
        let hi = if i < 3 { HI[i] } else { 0 };
        if c < lo {
            return false;
        }
        if c <= hi {
            return true;
        }
        i = wrapping_add(i, 1);
    }
    false
}
fn fixed() -> u64 {
    TABLE[2]
}
fn masked(i: u64) -> u64 {
    TABLE[i & 3]
}
fn local_const() -> u64 {
    let j: u64 = 1;
    TABLE[j]
}
fn small(i: u64) -> u8 {
    if i < 3 { SMALL[i] } else { 0 }
}
fn copied(i: u64) -> u64 {
    let t = TABLE;
    if i < 4 { t[i] } else { 0 }
}
fn main() -> i64 {
    let b = handle Fail[RuntimeError] in {
        look_raise(1) ^ look_raise(9)
    } with {
        return v => v,
        raise(error, resume) => 64,
    };
    let f = if flag(0) { 1 } else { 0 };
    let r = if real(1) > 2.0 { 2 } else { 0 };
    let s = if in_runs(32) { 4 } else { 0 };
    let t = if in_runs(20) { 8 } else { 0 };
    let w = whole();
    let x = look(2) ^ look(7) ^ b ^ f ^ r ^ s ^ t ^ w[3] ^ search(9) ^ fixed() ^ masked(6);
    wrapping_i64(x ^ local_const() ^ widen_u64(small(2)) ^ copied(3))
}
";

#[test]
fn vesper_constant_tables_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(TABLES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("tables", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "tables: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // look, look_raise, flag, real, whole, search, in_runs, fixed, masked,
        // copied and small, in both builds (and again for the JIT runs
        // off-cross).
        let min_emitted = if cross() { 22 } else { 44 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} table functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Struct and tuple results through the result pointer (#2411): structs of
/// word, narrow, `bool` and float fields (an `f32` field leaves its word
/// to be zeroed), a tuple, a one-field struct smaller than a word, and a
/// struct built from parameters and arithmetic. Each is built in the
/// result pointer on the optimize path and copied to it otherwise; `main`
/// reads the fields, so it stays with the walk.
const SRET_SOURCE: &str = "
struct Pair {
    a: i64,
    b: u32,
}
struct Mixed {
    flag: bool,
    half: f32,
    whole: f64,
    small: i8,
}
struct Tiny {
    x: u16,
}
fn pair(x: i64) -> Pair {
    Pair { a: wrapping_mul(x, 3), b: wrapping_u32(x) ^ 5 }
}
fn mixed(x: f64, c: bool) -> Mixed {
    let s: i8 = if c { -3 } else { 4 };
    Mixed { flag: !c, half: 1.5, whole: x * 2.0, small: s }
}
fn split(x: u64) -> (u64, f64) {
    (x >> 1, 0.25)
}
fn tiny(x: u16) -> Tiny {
    Tiny { x: x | 1 }
}
fn main() -> i64 {
    let p: Pair = pair(7);
    let m: Mixed = mixed(1.25, true);
    let (q, f) = split(40);
    let t: Tiny = tiny(8);
    let g: i64 = if m.flag || m.whole > 2.0 { 64 } else { 0 };
    let h: i64 = if f < 1.0 && m.half > 1.0 { 128 } else { 0 };
    p.a ^ widen_i64(p.b) ^ widen_i64(m.small) ^ wrapping_i64(q) ^ widen_i64(t.x) ^ g ^ h
}
";

#[test]
fn vesper_struct_results_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SRET_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the struct result program does not build: {e}");
        }
        let before = SRET.load(Ordering::Relaxed);
        let total = both("struct_results", &checked.world, true);
        let sret = SRET.load(Ordering::Relaxed) - before;
        eprintln!(
            "struct_results: {}; {sret} struct results emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // 4 functions, each with both optimizer settings. A cross target's
        // calling convention returns some of them differently (on Windows
        // x64 only 5 bodies take a result pointer).
        let min_sret = if cross() { 4 } else { 8 };
        assert!(
            sret >= min_sret,
            "only {sret} of the struct results came from Vesper (expected >= {min_sret})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Register results (#2581): on the optimize path a function that cannot
/// fail and returns a struct or tuple of at most two words builds it in a
/// local buffer and returns its words in registers (`FnAbi::result_words`):
/// a two-word struct, a one-word struct of narrow fields, a pair of words
/// and a struct with a field chosen by a branch. Unoptimized, the same
/// functions take a result pointer. `main` reads the fields, so it stays
/// with the walk.
const REGISTER_RESULT_SOURCE: &str = "
struct Span {
    start: i64,
    len: u32,
}
struct Bits {
    lo: u16,
    hi: u8,
    on: bool,
}
fn span(x: i64) -> Span {
    Span { start: wrapping_add(x, 9), len: wrapping_u32(x) & 255 }
}
fn bits(x: u16, on: bool) -> Bits {
    Bits { lo: x ^ 3, hi: 7, on: !on }
}
fn halves(x: u64) -> (u64, u64) {
    (x >> 32, x & 4294967295)
}
fn wide(x: i64, c: bool) -> Span {
    let n: u32 = if c { 2 } else { 3 };
    Span { start: wrapping_mul(x, 2), len: n }
}
fn main() -> i64 {
    let s: Span = span(5);
    let b: Bits = bits(40, false);
    let (hi, lo) = halves(77);
    let k: Span = wide(6, true);
    let on: i64 = if b.on { 256 } else { 0 };
    s.start ^ widen_i64(s.len) ^ widen_i64(b.lo) ^ widen_i64(b.hi) ^ wrapping_i64(lo)
        ^ wrapping_i64(hi) ^ k.start ^ widen_i64(k.len) ^ on
}
";

#[test]
fn vesper_register_results_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(REGISTER_RESULT_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the register result program does not build: {e}");
        }
        let before = REGISTER_RESULT.load(Ordering::Relaxed);
        let total = both("register_results", &checked.world, true);
        let registers = REGISTER_RESULT.load(Ordering::Relaxed) - before;
        eprintln!(
            "register_results: {}; {registers} register results emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // A cross target makes no JIT run, so each body is emitted once.
        let min_registers = if cross() {
            MIN_REGISTER_RESULTS / 2
        } else {
            MIN_REGISTER_RESULTS
        };
        assert!(
            registers >= min_registers,
            "only {registers} of the register results came from Vesper \
             (expected >= {min_registers})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Register-result bodies `vesper_register_results_match` must see
/// emitted from Vesper: three of `REGISTER_RESULT_SOURCE`'s optimized
/// functions, each compiled for its CLIF text and again for the JIT run
/// (once on a cross target).
const MIN_REGISTER_RESULTS: u64 = 6;

/// Struct results of functions that can fail (#2581): `fail_only`
/// functions returning a struct or tuple through the result pointer, built
/// from checked arithmetic, partial division and a re-raised call. A
/// failure exit returns the word 0 beside its tag, as any return of a
/// result-pointer function does. The handler in `main` stays with the
/// walk.
const FAIL_SRET_SOURCE: &str = "
struct Sum {
    total: i64,
    count: u32,
}
fn sum(a: i64, b: i64) -> Sum eff [Fail[ArithOverflow]] {
    Sum { total: a + b, count: 2 }
}
fn ratio(a: u64, b: u64) -> (u64, u64) eff [Fail[RuntimeError]] {
    (a / b, a % b)
}
fn scaled(a: i64, k: i64) -> Sum eff [Fail[ArithOverflow]] {
    let t: i64 = add_one(a) * k;
    Sum { total: t, count: 1 }
}
fn add_one(x: i64) -> i64 eff [Fail[ArithOverflow]] {
    x + 1
}
fn main() -> i64 {
    handle Fail[ArithOverflow] in {
        handle Fail[RuntimeError] in {
            let s: Sum = sum(4, 5);
            let (q, r) = ratio(17, 5);
            let k: Sum = scaled(6, 3);
            s.total ^ widen_i64(s.count) ^ wrapping_i64(q) ^ wrapping_i64(r) ^ k.total
        } with {
            return value => value,
            raise(error, resume) => 99,
        }
    } with {
        return value => value,
        raise(error, resume) => 98,
    }
}
";

#[test]
fn vesper_fail_struct_results_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FAIL_SRET_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the failing struct result program does not build: {e}");
        }
        let before = SRET.load(Ordering::Relaxed);
        let total = both("fail_struct_results", &checked.world, true);
        let sret = SRET.load(Ordering::Relaxed) - before;
        eprintln!(
            "fail_struct_results: {}; {sret} struct results emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            sret >= MIN_FAIL_STRUCT_RESULTS,
            "only {sret} of the failing struct results came from Vesper \
             (expected >= {MIN_FAIL_STRUCT_RESULTS})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Failing struct-result bodies `vesper_fail_struct_results_match` must
/// see emitted from Vesper: `sum`, `ratio` and `scaled`, in each build at
/// least once (off-cross each is compiled for its CLIF text and again for
/// the object, so 12 are emitted).
const MIN_FAIL_STRUCT_RESULTS: u64 = 6;

/// Small enums as words (#2581): on the optimize path an `Option` or a
/// small enum of word fields is kept as its words (`aggregates::scalar_enums`)
/// and a function that cannot fail returns them in registers. `find` and
/// `sign` return constructors and, recursively, a callee's words; `pick`
/// matches a callee's words. Recursion keeps the calls from being inlined.
const ENUM_WORDS_SOURCE: &str = "
enum Sign {
    Neg,
    Zero,
    Pos(u8),
}
fn find(x: i64) -> Option[i64] {
    if x > 100 {
        Option::None
    } else if x > 3 {
        Option::Some(wrapping_mul(x, 2))
    } else {
        find(wrapping_add(x, 5))
    }
}
fn sign(x: i64, depth: u32) -> Sign {
    if depth > 0 {
        sign(x, wrapping_sub(depth, 1))
    } else if x < 0 {
        Sign::Neg
    } else if x == 0 {
        Sign::Zero
    } else {
        Sign::Pos(7)
    }
}
fn pick(x: i64) -> i64 {
    match find(x) {
        Option::Some(v) => v,
        Option::None => 0,
    }
}
fn weigh(x: i64) -> i64 {
    match sign(x, 2) {
        Sign::Neg => 1,
        Sign::Zero => 2,
        Sign::Pos(n) => widen_i64(n),
    }
}
fn main() -> i64 {
    pick(2) ^ pick(500) ^ weigh(-4) ^ weigh(0) ^ weigh(9)
}
";

#[test]
fn vesper_enum_words_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(ENUM_WORDS_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the enum words program does not build: {e}");
        }
        let before = REGISTER_RESULT.load(Ordering::Relaxed);
        let emitted_before = EMITTED.load(Ordering::Relaxed);
        let total = both("enum_words", &checked.world, true);
        let registers = REGISTER_RESULT.load(Ordering::Relaxed) - before;
        let emitted = EMITTED.load(Ordering::Relaxed) - emitted_before;
        eprintln!(
            "enum_words: {}; {emitted} functions emitted from Vesper, {registers} returning \
             enum words",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            registers >= MIN_ENUM_WORD_RESULTS,
            "only {registers} enum word results came from Vesper \
             (expected >= {MIN_ENUM_WORD_RESULTS})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Enum-word bodies `vesper_enum_words_match` must see emitted from
/// Vesper: `find` and `sign` on the optimize path, at least once each.
const MIN_ENUM_WORD_RESULTS: u64 = 2;

/// A `Result[Unit, E]` local over nested enums (prism-h3's
/// `client_core_accept_uni`): the `Ok` payload is `Unit`, a scalar word
/// no integer register covers. Recursion keeps `step` from being inlined.
const UNIT_RESULT_SOURCE: &str = "
enum Reason {
    Short,
    Long(u64),
}
enum Conn {
    Frame { id: u64, why: Reason },
    Gone,
    Code(u64),
}
fn step(x: u64, depth: u32) -> Result[Unit, Conn] {
    if depth > 0 {
        step(x, wrapping_sub(depth, 1))
    } else if x > 100 {
        Result::Err(Conn::Frame { id: x, why: Reason::Long(x) })
    } else if x > 50 {
        Result::Err(Conn::Code(x))
    } else if x > 20 {
        Result::Err(Conn::Gone)
    } else {
        Result::Ok(())
    }
}
fn quiet(x: u64) -> u64 {
    let _r = step(x, 2);
    wrapping_add(x, 1)
}
fn drive(x: u64) -> u64 {
    let r = step(x, 2);
    match r {
        Result::Ok(_) => 1,
        Result::Err(Conn::Code(c)) => c,
        Result::Err(Conn::Frame { id, why }) => match why {
            Reason::Short => id,
            Reason::Long(n) => wrapping_add(id, n),
        },
        Result::Err(Conn::Gone) => 2,
    }
}
fn main() -> u64 {
    quiet(7) ^ drive(1) ^ drive(30) ^ drive(60) ^ drive(500)
}
";

#[test]
fn vesper_unit_result_words_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(UNIT_RESULT_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the unit result program does not build: {e}");
        }
        let emitted_before = EMITTED.load(Ordering::Relaxed);
        let total = both("unit_result", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - emitted_before;
        eprintln!(
            "unit_result: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= MIN_UNIT_RESULT_FUNCTIONS,
            "only {emitted} functions came from Vesper (expected >= {MIN_UNIT_RESULT_FUNCTIONS})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Bodies `vesper_unit_result_words_match` must see emitted from Vesper
/// across both optimizer settings: `quiet` and `drive`, twice each.
const MIN_UNIT_RESULT_FUNCTIONS: u64 = 4;

/// Early `return`s (`Op::Exit`, `Codegen::exit_to`) of results that are
/// not one register (#2832): a tuple and structs through the result
/// pointer or, optimized, from their buffer in registers; a string; and
/// an `Option` kept as words (recursion keeps `find` from being inlined).
const EARLY_RETURN_SOURCE: &str = "
struct Pair {
    a: i64,
    b: u32,
}
struct Wide {
    a: u64,
    b: u64,
    c: u64,
}
fn split(v: u64, d: u64) -> (u64, u64) {
    if d == 0 {
        return (0, 0);
    }
    (v ^ d, v & d)
}
fn pair(x: i64) -> Pair {
    if x < 0 {
        return Pair { a: x, b: 9 };
    }
    Pair { a: wrapping_mul(x, 2), b: 3 }
}
fn wide(x: u64) -> Wide {
    if x > 10 {
        return Wide { a: x, b: 1, c: 2 };
    }
    Wide { a: 0, b: x, c: wrapping_mul(x, 3) }
}
fn label(k: u32) -> Str {
    if k == 0 {
        return \"zero\";
    }
    if k == 1 {
        return \"one\";
    }
    \"many\"
}
fn find(x: i64) -> Option[i64] {
    if x > 100 {
        return Option::None;
    }
    if x > 3 {
        return Option::Some(wrapping_mul(x, 2));
    }
    find(wrapping_add(x, 5))
}
fn main() -> i64 {
    let (q, r) = split(17, 5);
    let (z, _) = split(4, 0);
    let p: Pair = pair(3);
    let o: Pair = pair(-2);
    let w: Wide = wide(12);
    let v: Wide = wide(4);
    let n: i64 = match find(2) {
        Option::Some(x) => x,
        Option::None => 0,
    };
    let m: i64 = match find(500) {
        Option::Some(x) => x,
        Option::None => 1,
    };
    let l: i64 = wrapping_i64(wrapping_add(wrapping_add(label(0).len(), label(1).len()), label(7).len()));
    wrapping_i64(q ^ r ^ z ^ w.a ^ v.c) ^ p.a ^ widen_i64(p.b) ^ o.a ^ n ^ m ^ l
}
";

/// The early-return functions `vesper_early_returns_match` must see
/// emitted from Vesper in each build.
const EARLY_RETURNS: [&str; 5] = ["split", "pair", "wide", "label", "find"];

#[test]
fn vesper_early_returns_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(EARLY_RETURN_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the early return program does not build: {e}");
        }
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("early_returns", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!(
            "early_returns: {}; emitted from Vesper: {names:?}",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        for f in EARLY_RETURNS {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6k: 1-word unary (`~`, `-`, `!`), bitwise (`&`, `|`, `^`),
/// `wrapping_neg_i8`/`i32`/`i64`, and `u64` bit builtins across both
/// optimized and unoptimized builds.
const SCALARS_6K: &str = "
fn unary_and_bits_64(a: i8, b: i32, c: i64, u: u64, flag: bool) -> i64 {
    let n8: i8 = wrapping_neg_i8(a);
    let n32: i32 = wrapping_neg_i32(b);
    let n64: i64 = wrapping_neg_i64(c);
    let inv: u64 = ~u;
    let b64: u32 = leading_zeros_u64(inv) ^ trailing_zeros_u64(inv) ^ count_ones_u64(inv);
    let m: i64 = if !flag {
        widen_i64(n8) | widen_i64(n32)
    } else {
        widen_i64(n8) & widen_i64(n32)
    };
    n64 ^ m ^ widen_i64(b64) ^ wrapping_i64(inv)
}
fn main() -> i64 {
    unary_and_bits_64(-12, 345, -6789, 0x00ff_00ff_00ff_00ff, false)
        ^ unary_and_bits_64(5, -9, 42, 17, true)
}
";

#[test]
fn vesper_scalar_bodies_part_6k() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6K);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6k scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6k", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6k: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 4 } else { 8 };
        assert!(
            emitted >= min_emitted,
            "part 6k functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6l: signed and unsigned integer comparisons across narrow & 64-bit
/// types plus range-proven `+`, `-`, `*` across both optimized and unoptimized
/// builds.
const SCALARS_6L: &str = "
fn cmp_matrix(a: i8, b: u8, c: i32, d: u32, e: i64, f: u64) -> i64 {
    let mut acc: i64 = 0;
    if a < 10 && a >= -20 {
        acc = wrapping_add(acc, 1);
    }
    if b <= 200 && b > 50 {
        acc = wrapping_add(acc, 2);
    }
    if c != 0 && c <= 1000 {
        acc = wrapping_add(acc, 4);
    }
    if d >= 10 && d < 500 {
        acc = wrapping_add(acc, 8);
    }
    if e > -100 && e < 100 && f >= 1 && f <= 1000 {
        let s: i64 = wrapping_sub(wrapping_mul(wrapping_add(e, 10), 2), 3);
        acc = wrapping_add(acc, s);
    }
    acc
}
fn main() -> i64 {
    cmp_matrix(-5, 120, 42, 99, 25, 500) ^ cmp_matrix(50, 10, 0, 600, 200, 0)
}
";

#[test]
fn vesper_scalar_bodies_part_6l() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6L);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6l scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6l", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6l: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 4 } else { 8 };
        assert!(
            emitted >= min_emitted,
            "part 6l functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6m: `()` unit-returning helpers, scalar constants, and recursive
/// scalar calls across both optimized and unoptimized builds.
const SCALARS_6M: &str = "
fn noop(x: i64) -> () {
    let _ = x;
    ()
}
fn fib(n: i64) -> i64 {
    if n <= 1 {
        n
    } else {
        wrapping_add(fib(wrapping_sub(n, 1)), fib(wrapping_sub(n, 2)))
    }
}
fn main() -> i64 {
    noop(42);
    fib(10)
}
";

#[test]
fn vesper_scalar_bodies_part_6m() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6M);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6m scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6m", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6m: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 3 } else { 6 };
        assert!(
            emitted >= min_emitted,
            "part 6m functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6n: nested `loop`s with `break`/`continue`, early `return` from a
/// nested loop, and `f64` compound writes inside loops across both optimized
/// and unoptimized builds.
const SCALARS_6N: &str = "
fn nested_loops(rows: u32, cols: u32, stop: i64) -> i64 {
    let mut sum: i64 = 0;
    let mut acc: f64 = 1.0;
    let mut r: u32 = 0;
    loop {
        if r >= rows {
            break;
        }
        let mut c: u32 = 0;
        loop {
            if c >= cols {
                break;
            }
            c = wrapping_add(c, 1);
            if c == 2 {
                continue;
            }
            sum = wrapping_add(sum, widen_i64(wrapping_add(r, c)));
            acc += 0.25;
            if sum > stop {
                return sum ^ saturating_i64(acc);
            }
        }
        acc *= 1.5;
        r = wrapping_add(r, 1);
    }
    sum ^ saturating_i64(acc)
}
fn main() -> i64 {
    nested_loops(4, 5, 100) ^ nested_loops(4, 5, 12)
}
";

#[test]
fn vesper_scalar_bodies_part_6n() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6N);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6n scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6n", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6n: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 4 } else { 8 };
        assert!(
            emitted >= min_emitted,
            "part 6n functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6o: `bool` `==`/`!=`, integer-to-float (`widen_f64`/`widen_f32`/
/// `nearest_f32`/`nearest_f64`), and saturating float-to-int conversions across
/// both optimized and unoptimized builds.
const SCALARS_6O: &str = "
fn int_float_roundtrip(a: i32, b: u32, c: i64, d: u64, p: bool, q: bool) -> i64 {
    let f1: f64 = widen_f64(a) + widen_f64(b);
    let f2: f64 = nearest_f64(c) - nearest_f64(d);
    let f3: f32 = nearest_f32(a) + nearest_f32(b);
    let total: f64 = sqrt(abs(f1 + f2)) + widen_f64(f3);
    let s8: i8 = saturating_i8(total);
    let u8v: u8 = saturating_u8(total);
    let s16: i16 = saturating_i16(total);
    let u16v: u16 = saturating_u16(total);
    let s32: i32 = saturating_i32(total);
    let u32v: u32 = saturating_u32(total);
    let eq_bit: i64 = if p == q { 1 } else { 0 };
    let ne_bit: i64 = if p != q { 2 } else { 0 };
    widen_i64(s8) ^ widen_i64(u8v) ^ widen_i64(s16) ^ widen_i64(u16v) ^ widen_i64(s32)
        ^ widen_i64(u32v) ^ eq_bit ^ ne_bit
}
fn main() -> i64 {
    int_float_roundtrip(-15, 42, 1000, 250, true, false)
        ^ int_float_roundtrip(7, 9, -50, 12, true, true)
}
";

#[test]
fn vesper_scalar_bodies_part_6o() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6O);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6o scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6o", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6o: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 4 } else { 8 };
        assert!(
            emitted >= min_emitted,
            "part 6o functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6p: multi-capability erased effect rows (`eff [ConstTime, Realtime]`),
/// mixed-lane direct calls (`f32`, `f64`, `i128`, `u128`, `bool`, `u8`, `i16`),
/// and full `f32`/`f64` comparison + unary `-` coverage across both optimized
/// and unoptimized builds.
const SCALARS_6P: &str = "
fn ct_rt_mix(a: u8, b: i16, w: i128, u: u128) -> i128 eff [ConstTime, Realtime] {
    let base: i128 = wrapping_add(w, widen_i128(b));
    let mask: i128 = widen_i128(a);
    wrapping_sub(base ^ mask, wrapping_i128(u & 255))
}
fn flt_cmp_all(a: f32, b: f32, x: f64, y: f64) -> i64 {
    let mut acc: i64 = 0;
    if -a < b && a <= b {
        acc = wrapping_add(acc, 1);
    }
    if a != b && b > a {
        acc = wrapping_add(acc, 2);
    }
    if -x < y && x <= y && y >= x && x != y {
        acc = wrapping_add(acc, 4);
    }
    if a == a && x == x {
        acc = wrapping_add(acc, 8);
    }
    acc
}
fn main() -> i64 {
    let w: i128 = ct_rt_mix(17, -42, widen_i128(1000), widen_u128(99));
    let c: i64 = flt_cmp_all(1.25, 2.5, 3.5, 4.75);
    wrapping_i64(w) ^ c
}
";

#[test]
fn vesper_scalar_bodies_part_6p() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6P);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6p scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6p", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6p: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 4 } else { 8 };
        assert!(
            emitted >= min_emitted,
            "part 6p functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6q: `f32` math intrinsics (`sqrt`/`abs`/`floor`/`ceil`/`round`/`trunc`/
/// `min`/`max`/`fma`), `f32` compound writes (`+=`/`-=`/`*=`/`/=`), and `u128`
/// multi-branch recursive functions across both optimized and unoptimized
/// builds.
const SCALARS_6Q: &str = "
fn f32_math_all(a: f32, b: f32) -> i64 {
    let mut x: f32 = abs(a);
    x += b;
    x -= 0.5;
    x *= 2.0;
    x /= 4.0;
    let s: f32 = sqrt(x);
    let m: f32 = fma(s, 0.5, min(floor(x), max(ceil(x), round(trunc(x)))));
    widen_i64(to_bits_f32(m))
}
fn u128_step(n: u128, acc: u128) -> u128 {
    if n == 0 {
        acc
    } else if n <= 2 {
        wrapping_add(acc, n)
    } else if n > 5 && n != 7 {
        u128_step(wrapping_sub(n, 2), wrapping_add(acc, n))
    } else {
        u128_step(wrapping_sub(n, 1), acc ^ n)
    }
}
fn main() -> i64 {
    let f: i64 = f32_math_all(-3.5, 5.25);
    let u: u128 = u128_step(widen_u128(9), widen_u128(1));
    f ^ wrapping_i64(wrapping_u64(u))
}
";

#[test]
fn vesper_scalar_bodies_part_6q() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6Q);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6q scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6q", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6q: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 3 } else { 6 };
        assert!(
            emitted >= min_emitted,
            "part 6q functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6r: `Op::Project` scalar field projection on `LANE_PRODUCT` struct and
/// tuple values across both optimized and unoptimized builds.
const SCALARS_6R: &str = "
struct Pair {
    x: i64,
    y: f64,
    z: u32,
}
fn make_pair(x: i64, y: f64, z: u32) -> Pair {
    Pair { x: x, y: y, z: z }
}
fn project_pair(a: i64, b: f64, c: u32) -> i64 {
    let x: i64 = make_pair(a, b, c).x;
    let y: f64 = make_pair(a, b, c).y;
    let z: u32 = make_pair(a, b, c).z;
    wrapping_add(x, widen_i64(z)) ^ saturating_i64(y)
}
fn main() -> i64 {
    project_pair(100, 23.5, 42)
}
";

#[test]
fn vesper_scalar_bodies_part_6r() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6R);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6r scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6r", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6r: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 2 } else { 4 };
        assert!(
            emitted >= min_emitted,
            "part 6r functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6s: `INST_PROJECT` on `LANE_PRODUCT` struct literals with `i64` and
/// `f64` fields, asserting that the projecting function itself emits from
/// Vesper with 0 CLIF/object/run differences.
const SCALARS_6S: &str = "
struct Record {
    a: i64,
    b: f64,
    c: i64,
}
fn project_literal(x: i64, y: f64, z: i64) -> i64 {
    let a: i64 = Record { a: x, b: y, c: z }.a;
    let b: f64 = Record { a: x, b: y, c: z }.b;
    let c: i64 = Record { a: x, b: y, c: z }.c;
    wrapping_add(a, c) ^ saturating_i64(b)
}
fn main() -> i64 {
    project_literal(100, 12.5, 33) ^ project_literal(50, -4.5, -11)
}
";

#[test]
fn vesper_scalar_bodies_part_6s() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6S);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6s scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6s", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6s: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 2 } else { 4 };
        assert!(
            emitted >= min_emitted,
            "part 6s functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6t: `LANE_PRODUCT` `in` parameters and `Op::Read` scalar field paths
/// (`INST_READ_FIELD`), including single-step and nested field reads.
const SCALARS_6T: &str = "
struct Vec2 {
    x: i64,
    y: f64,
}
struct Nested {
    a: Vec2,
    z: i64,
}
fn read_vec(v: Vec2) -> i64 {
    wrapping_add(v.x, saturating_i64(v.y))
}
fn read_nested(n: Nested) -> i64 {
    wrapping_add(n.a.x, n.z) ^ saturating_i64(n.a.y)
}
fn main() -> i64 {
    let v: Vec2 = Vec2 { x: 40, y: 2.5 };
    let n: Nested = Nested { a: Vec2 { x: 100, y: 7.5 }, z: 23 };
    read_vec(v) ^ read_nested(n)
}
";

#[test]
fn vesper_scalar_bodies_part_6t() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6T);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6t scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6t", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6t: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 2 } else { 4 };
        assert!(
            emitted >= min_emitted,
            "part 6t functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6u: `LANE_PRODUCT` local variables (`Op::Bind`), `Op::Read` scalar
/// field paths on product locals, and `Pass::In` `Op::Read` of product locals.
const SCALARS_6U: &str = "
struct Vec2 {
    x: i64,
    y: f64,
}
fn local_product_fields(a: i64, b: f64) -> i64 {
    let p: Vec2 = Vec2 { x: a, y: b };
    wrapping_add(p.x, saturating_i64(p.y))
}
fn main() -> i64 {
    local_product_fields(100, 12.5) ^ local_product_fields(-30, 4.5)
}
";

#[test]
fn vesper_scalar_bodies_part_6u() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6U);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6u scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6u", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6u: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 2 } else { 4 };
        assert!(
            emitted >= min_emitted,
            "part 6u functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Part 6v: `PASS_SINK` `Op::Read` of `copy` `LANE_PRODUCT` values and
/// `Op::Data` with nested `LANE_PRODUCT` fields (`STORE_AGGREGATE`).
const SCALARS_6V: &str = "
copy struct Inner {
    x: i64,
    y: f64,
}
fn copy_and_read(a: i64, b: f64) -> i64 {
    let p: Inner = Inner { x: a, y: b };
    let q: Inner = p;
    wrapping_add(q.x, saturating_i64(q.y))
}
fn main() -> i64 {
    copy_and_read(100, 12.5) ^ copy_and_read(-30, 4.5)
}
";

#[test]
fn vesper_scalar_bodies_part_6v() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6V);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the part 6v scalar program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6v", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6v: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 2 } else { 4 };
        assert!(
            emitted >= min_emitted,
            "part 6v functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Struct fields of parameters (#2811): struct fields read by value
/// (copied out of their place) and chosen by an `if`, and scalar, nested
/// and struct fields of `inout` parameters assigned. A loop keeps each
/// callee a call (`ir_inline` does not inline a graph with one).
const FIELDS_SOURCE: &str = "
copy struct Pair {
    lo: u64,
    hi: u64,
}
copy struct Cell {
    tag: u8,
    on: bool,
    w: f64,
    p: Pair,
}
copy struct Two {
    a: Pair,
    b: Pair,
    k: u64,
}
fn choose(t: Two, first: bool) -> Pair {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    if first { t.a } else { t.b }
}
fn inner(c: Cell) -> Pair {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    c.p
}
fn flip(t: Two) -> Two {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    Two { a: t.b, b: t.a, k: t.k }
}
fn swap_pairs(inout t: Two) -> u64 {
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        let a = t.a;
        t.a = t.b;
        t.b = a;
        t.k = wrapping_add(t.k, 1);
        i = wrapping_add(i, 1);
    }
    t.k
}
fn set_cell(inout c: Cell, x: u64) -> u64 {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        c.tag = 200;
        c.on = !c.on;
        c.w = 2.5;
        c.p.lo = wrapping_add(x, i);
        c.p.hi = wrapping_add(c.p.hi, x);
        i = wrapping_add(i, 1);
    }
    c.p.lo
}
fn rebuild(inout c: Cell, q: Pair) -> u64 {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        c.p = q;
        c.p = Pair { lo: c.p.hi, hi: 9 };
        i = wrapping_add(i, 1);
    }
    c.p.hi
}
fn main() -> i64 {
    let mut b = Two { a: Pair { lo: 1, hi: 2 }, b: Pair { lo: 3, hi: 4 }, k: 5 };
    let k = swap_pairs(inout b);
    let p = choose(b, true);
    let q = choose(b, false);
    let mut c = Cell { tag: 1, on: false, w: 0.5, p: Pair { lo: 7, hi: 8 } };
    let lo = set_cell(inout c, 11);
    let hi = rebuild(inout c, q);
    let r = inner(c);
    let f = flip(b);
    let w: u64 = if c.on && c.w > 1.0 { 64 } else { 0 };
    wrapping_i64(k ^ p.lo ^ q.hi ^ lo ^ hi ^ r.lo ^ f.a.hi ^ c.p.hi ^ widen_u64(c.tag) ^ w)
}
";

#[test]
fn vesper_struct_field_reads_and_writes_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FIELDS_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the struct fields program does not build: {e}");
        }
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("struct_fields", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "struct fields: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // A cross build compiles each setting once (no run).
        let min_emitted = if cross() {
            MIN_FIELD_BODIES / 2
        } else {
            MIN_FIELD_BODIES
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} struct field bodies came from Vesper (expected >= {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `FIELDS_SOURCE`'s `choose`, `inner`, `flip`, `swap_pairs` and
/// `set_cell` at both optimizer settings, each compiled for its object
/// and its run. `rebuild` assigns a constructed struct to a field, which
/// stays on the walk, and `main` lends `inout` structs to calls.
const MIN_FIELD_BODIES: u64 = 20;

/// Struct fields of locals (#2895): fields of struct locals read by value
/// and assigned, scalar, nested and whole-struct. On the optimize path
/// `split_sum`, `kept` and `swap_halves` build a constructor in its
/// parent's storage (`NESTED_SOURCE` covers those homes, `SPLIT_SOURCE`
/// split locals); `wide`'s local is too wide to split and stays in memory
/// at both settings. A loop keeps each callee a call.
const LOCAL_FIELDS_SOURCE: &str = "
copy struct Pair {
    lo: u64,
    hi: u64,
}
copy struct Box2 {
    a: Pair,
    b: Pair,
    k: u64,
}
fn total(t: Box2) -> u64 {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    wrapping_add(t.a.lo, wrapping_add(t.b.hi, t.k))
}
fn split_sum(x: u64) -> u64 {
    let mut t = Box2 { a: Pair { lo: x, hi: 2 }, b: Pair { lo: 3, hi: 4 }, k: 5 };
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        t.a.lo = wrapping_add(t.a.lo, i);
        t.k = wrapping_add(t.k, t.b.hi);
        i = wrapping_add(i, 1);
    }
    wrapping_add(t.a.lo, t.k)
}
fn kept(x: u64) -> u64 {
    let mut t = Box2 { a: Pair { lo: x, hi: 2 }, b: Pair { lo: 3, hi: 4 }, k: 5 };
    let mut s: u64 = 0;
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        s = wrapping_add(s, total(t));
        s = wrapping_add(s, total(t));
        s = wrapping_add(s, total(t));
        i = wrapping_add(i, 1);
    }
    t.k = s;
    let p = t.a;
    t.b = p;
    let q = t.b;
    wrapping_add(t.k, wrapping_add(q.lo, total(t)))
}
fn swap_halves(x: u64) -> u64 {
    let mut t = Box2 { a: Pair { lo: x, hi: 2 }, b: Pair { lo: 3, hi: 4 }, k: 5 };
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        let a = t.a;
        t.a = t.b;
        t.b = a;
        s_touch(t);
        i = wrapping_add(i, 1);
    }
    wrapping_add(t.a.hi, total(t))
}
fn s_touch(t: Box2) -> u64 {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    t.k
}
copy struct Wide {
    p0: Pair,
    p1: Pair,
    p2: Pair,
    p3: Pair,
    p4: Pair,
    p5: Pair,
    p6: Pair,
    p7: Pair,
    p8: Pair,
}
fn make_wide(x: u64) -> Wide {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    let p = Pair { lo: x, hi: 1 };
    Wide { p0: p, p1: p, p2: p, p3: p, p4: p, p5: p, p6: p, p7: p, p8: p }
}
fn wide(x: u64) -> u64 {
    let mut w = make_wide(x);
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        w.p8.hi = wrapping_add(w.p8.hi, w.p0.lo);
        let q = w.p1;
        w.p2 = q;
        w.p1 = w.p3;
        i = wrapping_add(i, 1);
    }
    wrapping_add(w.p8.hi, wrapping_add(w.p2.lo, w.p1.hi))
}
fn main() -> i64 {
    wrapping_i64(split_sum(7) ^ kept(9) ^ swap_halves(11) ^ wide(13))
}
";

#[test]
fn vesper_struct_local_fields_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(LOCAL_FIELDS_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the struct local fields program does not build: {e}");
        }
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("struct_local_fields", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "struct local fields: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // A cross build compiles each setting once (no run).
        let min_emitted = if cross() {
            MIN_LOCAL_FIELD_BODIES / 2
        } else {
            MIN_LOCAL_FIELD_BODIES
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} struct local field bodies came from Vesper (expected >= {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `LOCAL_FIELDS_SOURCE`'s eight functions at both optimizer settings,
/// each compiled for its object and its run.
const MIN_LOCAL_FIELD_BODIES: u64 = 32;

/// A whole struct assigned to a local or an `inout` parameter that stays in
/// memory (`Codegen::expr`'s `Assign` of a name): a call's result and a
/// constructor, which the optimize path may build in the destination itself
/// (`Home::Place`, the write then emits nothing), and the same results
/// assigned to a field. `Wide` is too wide to split. A loop keeps each
/// callee a call. `Holder` is a drop slot that owns a sequence: assigning
/// it frees what it held first (`seq_drop_overwrite`), as does `s = ...`
/// for a sequence slot. `set_items` replaces an owning field through an
/// `inout` parameter, which the walk frees first (`drop_replaced`): the plan
/// leaves it to the walk.
const WHOLE_WRITES_SOURCE: &str = "
copy struct Pair {
    lo: u64,
    hi: u64,
}
copy struct Wide {
    p0: Pair,
    p1: Pair,
    p2: Pair,
    p3: Pair,
    p4: Pair,
    p5: Pair,
    p6: Pair,
    p7: Pair,
    p8: Pair,
}
fn make_pair(x: u64) -> Pair {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    Pair { lo: x, hi: i }
}
fn make_wide(x: u64) -> Wide {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    let p = make_pair(x);
    Wide { p0: p, p1: p, p2: p, p3: p, p4: p, p5: p, p6: p, p7: p, p8: p }
}
fn whole_call(x: u64) -> u64 {
    let mut w = make_wide(x);
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        w = make_wide(wrapping_add(x, i));
        i = wrapping_add(i, 1);
    }
    wrapping_add(w.p0.lo, w.p8.hi)
}
fn whole_built(x: u64) -> u64 {
    let mut w = make_wide(x);
    let p = make_pair(wrapping_add(x, 1));
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        w = Wide { p0: p, p1: p, p2: p, p3: p, p4: p, p5: p, p6: p, p7: p, p8: make_pair(i) };
        i = wrapping_add(i, 1);
    }
    wrapping_add(w.p1.lo, w.p8.hi)
}
fn whole_param(inout w: Wide, x: u64) {
    w = make_wide(x);
    w.p3 = make_pair(x);
    w.p4 = Pair { lo: x, hi: x };
}
fn param_caller(x: u64) -> u64 {
    let mut w = make_wide(1);
    whole_param(inout w, x);
    wrapping_add(w.p3.lo, w.p4.hi)
}
fn field_calls(x: u64) -> u64 {
    let mut w = make_wide(x);
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        w.p2 = make_pair(i);
        w.p5 = Pair { lo: i, hi: x };
        i = wrapping_add(i, 1);
    }
    wrapping_add(w.p2.hi, w.p5.lo)
}
fn fresh(n: u64) -> ChunkSeq[u64] {
    // Recursive, so the optimizer keeps the calls to it.
    if n > 1000 {
        return fresh(wrapping_sub(n, 1000));
    }
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(n);
    s
}
fn replaced(n: u64) -> u64 {
    let mut s = fresh(n);
    s = fresh(wrapping_add(n, 1));
    s.len()
}
struct Holder {
    items: ChunkSeq[u64],
    n: u64,
}
fn make_holder(n: u64) -> Holder {
    Holder { items: fresh(n), n: n }
}
fn rebuilt(n: u64) -> u64 {
    let mut h = make_holder(n);
    h = make_holder(wrapping_add(n, 1));
    h.n
}
fn set_items(inout h: Holder, n: u64) {
    // Recursive, so the optimizer keeps the calls to it.
    if n > 1000 {
        set_items(inout h, wrapping_sub(n, 1000));
        return;
    }
    let items = fresh(n);
    h.items = items;
}
fn owning_field(n: u64) -> u64 {
    let mut h = make_holder(n);
    set_items(inout h, wrapping_add(n, 1));
    h.n
}
fn main() -> i64 {
    wrapping_i64(
        whole_call(7) ^ whole_built(9) ^ param_caller(11) ^ field_calls(13) ^ replaced(15)
            ^ rebuilt(17) ^ owning_field(19)
    )
}
";

#[test]
fn vesper_whole_struct_writes_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(WHOLE_WRITES_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the whole struct writes program does not build: {e}");
        }
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("whole_struct_writes", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "whole struct writes: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // A cross build compiles each setting once (no run).
        let min_emitted = if cross() {
            MIN_WHOLE_WRITE_BODIES / 2
        } else {
            MIN_WHOLE_WRITE_BODIES
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} whole struct write bodies came from Vesper (expected >= {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `WHOLE_WRITES_SOURCE`'s functions emitted from Vesper on this test's
/// thread, both settings, both comparisons of a JIT-running host.
const MIN_WHOLE_WRITE_BODIES: u64 = 32;

/// Struct locals the optimize path splits into word variables (#2924,
/// `aggregates::split_locals`): scalar fields read and assigned, struct
/// fields and whole structs assigned (loaded from a copy), a split local
/// bound to another (`split_copy`), whole reads passed to a call (fresh
/// storage), split locals bound by a tuple pattern and a match arm,
/// compound assignments of their words, and narrow, `bool`, `f32`, `f64`
/// and `i128` words. A loop keeps each
/// callee a call and makes splitting the cheaper choice.
const SPLIT_SOURCE: &str = "
copy struct Pair {
    lo: u64,
    hi: u64,
}
copy struct Box2 {
    a: Pair,
    b: Pair,
    k: u64,
}
copy struct Wide {
    lo: u64,
    big: i128,
}
copy struct Mix {
    tag: u8,
    on: bool,
    w: f64,
    h: f32,
    n: i32,
}
fn make_pair(x: u64) -> Pair {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    Pair { lo: x, hi: wrapping_add(x, 1) }
}
fn make_mix(x: u8) -> Mix {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    Mix { tag: x, on: false, w: 0.5, h: 1.5, n: 3 }
}
fn total(t: Box2) -> u64 {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    wrapping_add(t.a.lo, wrapping_add(t.b.hi, t.k))
}
fn sum_fields(b: Box2) -> u64 {
    let mut t = b;
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        t.a.lo = wrapping_add(t.a.lo, i);
        t.k = wrapping_add(t.k, t.b.hi);
        i = wrapping_add(i, 1);
    }
    wrapping_add(t.a.lo, t.k)
}
fn copy_split(b: Box2) -> u64 {
    let mut t = b;
    let mut s: u64 = 0;
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        t.k = wrapping_add(t.k, t.a.hi);
        let u = t;
        s = wrapping_add(s, wrapping_add(u.k, u.b.lo));
        i = wrapping_add(i, 1);
    }
    s
}
fn whole_writes(b: Box2) -> u64 {
    let mut t = b;
    let mut s: u64 = 0;
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        t.a = make_pair(i);
        t.b = t.a;
        s = wrapping_add(s, wrapping_add(t.a.lo, t.b.hi));
        t = b;
        t.k = s;
        i = wrapping_add(i, 1);
    }
    wrapping_add(s, total(t))
}
fn mixed(x: u8) -> u64 {
    let mut m = make_mix(x);
    let mut s: u64 = 0;
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        m.tag = 200;
        m.on = !m.on;
        m.w = m.w + 1.5;
        m.h = m.h * 2.0;
        m.n = -7;
        if m.on && m.w > 1.0 && m.h > 2.0 {
            s = wrapping_add(s, widen_u64(m.tag));
        }
        i = wrapping_add(i, 1);
    }
    s
}
fn compound(b: Box2, x: u8) -> u64 {
    let mut t = b;
    let mut m = make_mix(x);
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        t.k %= 7;
        t.b.hi %= 5;
        t.a.hi /= 2;
        m.tag /= 3;
        m.w += 1.5;
        m.w -= 0.25;
        m.h *= 2.0;
        i = wrapping_add(i, 1);
    }
    if m.w > 2.0 && m.h > 2.0 {
        wrapping_add(t.k, wrapping_add(t.b.hi, widen_u64(m.tag)))
    } else {
        t.a.hi
    }
}
fn wide_lo(w: Wide) -> u64 {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    w.lo
}
fn wide_words(x: u64) -> u64 {
    let mut w = Wide { lo: x, big: 5 };
    let mut s: u64 = 0;
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        w.big = -7;
        w.lo = wrapping_add(w.lo, i);
        let u = w;
        s = wrapping_add(s, wide_lo(u));
        if w.big < 0 {
            s = wrapping_add(s, 1);
        }
        i = wrapping_add(i, 1);
    }
    s
}
fn maybe_pair(x: u64) -> Option[Pair] {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    if x == 1 {
        return Option::None;
    }
    Option::Some(make_pair(x))
}
fn destructure(x: u64) -> u64 {
    let mut s: u64 = 0;
    let mut i: u64 = 0;
    loop {
        if i >= 3 {
            break;
        }
        let (p, q) = (make_pair(i), make_pair(x));
        let r = match maybe_pair(i) {
            Option::Some(v) => v,
            Option::None => q,
        };
        s = wrapping_add(s, wrapping_add(p.lo, wrapping_add(q.hi, r.hi)));
        i = wrapping_add(i, 1);
    }
    s
}
fn main() -> i64 {
    let x = Box2 { a: Pair { lo: 1, hi: 2 }, b: Pair { lo: 3, hi: 4 }, k: 5 };
    let a = sum_fields(x);
    let b = copy_split(x);
    let c = whole_writes(x);
    let d = mixed(5);
    let e = destructure(7);
    let f = compound(x, 9);
    let g = wide_words(4);
    wrapping_i64(a ^ b ^ c ^ d ^ e ^ f ^ g)
}
";

#[test]
fn vesper_split_struct_locals_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SPLIT_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the split locals program does not build: {e}");
        }
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("split_struct_locals", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "split struct locals: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // A cross build compiles each setting once (no run).
        let min_emitted = if cross() {
            MIN_SPLIT_BODIES / 2
        } else {
            MIN_SPLIT_BODIES
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} split local bodies came from Vesper (expected >= {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `SPLIT_SOURCE`'s bodies from Vesper, each compiled for its object and
/// its run: `make_pair`, `make_mix`, `total`, `sum_fields`, `copy_split`,
/// `maybe_pair`, `destructure` (whose tuple pattern binds a split local)
/// and `main` (whose constructors build in their parents) at both
/// optimizer settings, and `whole_writes`, `mixed`, `compound` and
/// `wide_words` (which split their locals) optimized.
const MIN_SPLIT_BODIES: u64 = 40;

/// Constructors built in a field of a later constructor (#2924,
/// `aggregates::plan`'s `Home::Field`): in the result buffer, in a parent
/// bound to a local (whose storage is a stack slot made when its first
/// field resolves), a call's result written straight into a field, an
/// enum payload past its tag and an `f32` field's word zeroed.
const NESTED_SOURCE: &str = "
copy struct Pair {
    lo: u64,
    hi: u64,
}
copy struct Box2 {
    a: Pair,
    b: Pair,
    k: u64,
}
copy struct Mix {
    h: f32,
    n: u64,
}
copy struct Wrap {
    m: Mix,
    p: Pair,
}
fn make_pair(x: u64) -> Pair {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    Pair { lo: x, hi: wrapping_add(x, 1) }
}
fn total(t: Box2) -> u64 {
    let mut i: u64 = 0;
    loop {
        if i >= 2 {
            break;
        }
        i = wrapping_add(i, 1);
    }
    wrapping_add(t.a.lo, wrapping_add(t.b.hi, t.k))
}
fn nest(x: u64) -> Box2 {
    Box2 { a: Pair { lo: x, hi: 2 }, b: make_pair(x), k: 7 }
}
fn nest_local(x: u64) -> u64 {
    let t = Box2 { a: make_pair(x), b: Pair { lo: 3, hi: x }, k: 1 };
    wrapping_add(total(t), t.k)
}
fn wrap(x: u64) -> Wrap {
    Wrap { m: Mix { h: 1.5, n: x }, p: Pair { lo: x, hi: x } }
}
fn some_pair(x: u64) -> Option[Pair] {
    if x > 3 {
        return Option::None;
    }
    Option::Some(Pair { lo: x, hi: 9 })
}
fn main() -> i64 {
    let a = total(nest(4));
    let b = nest_local(5);
    let w = wrap(6);
    let c = match some_pair(2) {
        Option::Some(p) => wrapping_add(p.lo, p.hi),
        Option::None => 0,
    };
    let d = total(Box2 { a: Pair { lo: 1, hi: 2 }, b: Pair { lo: 3, hi: 4 }, k: 5 });
    wrapping_i64(a ^ b ^ c ^ d ^ w.p.hi ^ w.m.n)
}
";

#[test]
fn vesper_nested_constructors_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(NESTED_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the nested constructors program does not build: {e}");
        }
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("nested_constructors", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "nested constructors: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_NESTED_BODIES / 2
        } else {
            MIN_NESTED_BODIES
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} nested constructor bodies came from Vesper (expected >= {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `NESTED_SOURCE`'s bodies from Vesper, each compiled for its object and
/// its run, at both optimizer settings: `make_pair` is inlined into `nest`
/// and `nest_local` through a block parameter built in its field, and
/// `main`'s `Some(p)` arm destructures into a split local.
const MIN_NESTED_BODIES: u64 = 26;

/// `inout` scalar parameters (#2563): each is loaded at entry, read through
/// its address and stored through it at every definition, with a loop, a
/// narrow integer, a `bool`, a float and a compound write. `bump` and
/// `narrow` lend their own `inout` parameters on to themselves, and `twice`
/// and `main` lend register locals (a scratch word on the optimize path);
/// recursion keeps each callee a call through `ir_inline`.
const INOUT_SOURCE: &str = "
fn steps(n: u64) -> i64 {
    if n == 0 {
        return 0;
    }
    wrapping_add(steps(wrapping_sub(n, 1)), 1)
}
fn bump(inout x: i64, by: i64, n: u64) -> i64 {
    if n == 0 {
        return x;
    }
    let mut i: i64 = 0;
    loop {
        if i >= by {
            break;
        }
        x = wrapping_add(x, i);
        if x > 100 {
            x = wrapping_sub(x, 7);
        }
        i = wrapping_add(i, 1);
    }
    x = x ^ 5;
    bump(inout x, by, wrapping_sub(n, 1))
}
fn narrow(inout b: u8, inout flag: bool, n: u64) -> u8 {
    if n == 0 {
        return b;
    }
    b = b | 1;
    b = b & 127;
    flag = !flag;
    narrow(inout b, inout flag, wrapping_sub(n, 1))
}
fn scale(inout f: f64, k: f64, n: u64) -> f64 {
    if n == 0 {
        return f;
    }
    f = f * k + 0.5;
    f *= 0.75;
    if steps(n) > 3 { f } else { k }
}
fn twice(v: i64) -> i64 {
    let mut t: i64 = v;
    let r: i64 = bump(inout t, 2, 2);
    wrapping_add(r, t)
}
fn main() -> i64 {
    let mut x: i64 = 3;
    let mut b: u8 = 4;
    let mut flag: bool = false;
    let mut f: f64 = 1.5;
    let r: i64 = bump(inout x, 9, 3);
    let c: u8 = narrow(inout b, inout flag, 3);
    let g: f64 = scale(inout f, 1.25, 4);
    let h: i64 = if flag && g > 2.0 { 64 } else { 0 };
    r ^ x ^ widen_i64(c) ^ widen_i64(b) ^ h ^ twice(11)
}
";

#[test]
fn vesper_inout_scalar_parameters_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(INOUT_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the inout program does not build: {e}");
        }
        let (pointers_before, emitted_before) = (
            POINTERS.load(Ordering::Relaxed),
            EMITTED.load(Ordering::Relaxed),
        );
        let total = both("inout_scalars", &checked.world, true);
        let pointers = POINTERS.load(Ordering::Relaxed) - pointers_before;
        let emitted = EMITTED.load(Ordering::Relaxed) - emitted_before;
        eprintln!(
            "inout_scalars: {}; {pointers} bodies with inout scalars emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // A cross target runs nothing, so each body is counted once per
        // optimizer setting instead of twice.
        let runs = if cross() { 1 } else { 2 };
        let min_inout = MIN_INOUT_BODIES * runs;
        let min_program = MIN_INOUT_PROGRAM_BODIES * runs;
        assert!(
            pointers >= min_inout,
            "only {pointers} inout bodies came from Vesper (expected >= {min_inout})"
        );
        // Every function, `twice` and `main` too (their locals lent
        // through scratch words on the optimize path).
        assert!(
            emitted >= min_program,
            "only {emitted} bodies came from Vesper (expected >= {min_program})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Every body of `INOUT_SOURCE`'s six functions at both optimizer
/// settings, counted once per comparison as `MIN_INOUT_BODIES` is.
const MIN_INOUT_PROGRAM_BODIES: u64 = 12;

/// The bodies of `INOUT_SOURCE` with an `inout` parameter that must come
/// from Vesper: `bump`, `narrow` and `scale` at both optimizer settings,
/// once per comparison (a JIT-running host compares each setting twice).
const MIN_INOUT_BODIES: u64 = 6;

/// Strings and slices (#2653): `Str` and `String` `len`, `as_str`,
/// `as_bytes` and `byte_at` (raising `IndexOutOfBounds` through the
/// failure record), and slice `len` and checked elements of each stride
/// (`u8`, `u16`, `u32`, `i32`, `u64`, `f64`). `main` builds the sequences
/// and handles the raise, so it stays with the walk. Optimized, a slice
/// parameter is read once at entry (`bounds_hoist::header_hoists`), its
/// header words then loaded as read-only memory.
const STRINGS_SLICES: &str = "
fn text_len(in s: String) -> u64 {
    s.len()
}
fn view_len(in s: Str) -> u64 {
    wrapping_add(s.len(), 1)
}
fn whole_len(in s: String) -> u64 {
    view_len(in s.as_str())
}
fn bytes_len(in s: Str) -> u64 {
    words_of(in s.as_bytes())
}
fn words_of(in xs: Slice[u8]) -> u64 {
    wrapping_mul(xs.len(), 3)
}
fn byte_of(in s: Str, i: u64) -> u64 eff [Fail[RuntimeError]] {
    widen_u64(s.byte_at(i))
}
fn byte_pair(in s: String, i: u64) -> u64 eff [Fail[RuntimeError]] {
    let a: u8 = s.byte_at(i);
    let b: u8 = s.byte_at(wrapping_add(i, 1));
    widen_u64(a) ^ wrapping_mul(widen_u64(b), 256)
}
fn pick_word(in xs: Slice[u64], i: u64) -> u64 eff [Fail[RuntimeError]] {
    wrapping_add(xs[i], xs.len())
}
fn pick_small(in xs: Slice[u8], in ys: Slice[u32], i: u64) -> u64 eff [Fail[RuntimeError]] {
    wrapping_add(widen_u64(xs[i]), widen_u64(ys[i]))
}
fn pick_half(in xs: Slice[u16], in zs: Slice[i32], i: u64) -> i64 eff [Fail[RuntimeError]] {
    wrapping_add(widen_i64(xs[i]), widen_i64(zs[i]))
}
fn pick_float(in fs: Slice[f64], i: u64) -> f64 eff [Fail[RuntimeError]] {
    fs[i] * 2.0
}
fn main() -> i64 {
    let s: String = \"hello, world\";
    let mut w: ChunkSeq[u64] = ChunkSeq::new[u64]();
    w.push(7);
    w.push(11);
    let mut h: ChunkSeq[u16] = ChunkSeq::new[u16]();
    h.push(300);
    h.push(40000);
    let mut q: ChunkSeq[u32] = ChunkSeq::new[u32]();
    q.push(70000);
    q.push(5);
    let mut z: ChunkSeq[i32] = ChunkSeq::new[i32]();
    z.push(-3);
    z.push(9);
    let mut f: ChunkSeq[f64] = ChunkSeq::new[f64]();
    f.push(1.5);
    f.push(-2.25);
    let lens = text_len(in s) ^ view_len(in \"abc\") ^ whole_len(in s) ^ bytes_len(in \"wxyz\");
    handle Fail[RuntimeError] in {
        let a = byte_of(in \"abc\", 1) ^ byte_pair(in s, 3) ^ pick_word(in w.as_slice(), 1);
        let b = pick_small(in s.as_bytes(), in q.as_slice(), 0) ^ lens;
        let c = pick_half(in h.as_slice(), in z.as_slice(), 1);
        let d = saturating_i64(pick_float(in f.as_slice(), 1));
        let e = byte_of(in \"abc\", 3);
        wrapping_i64(a ^ b) ^ c ^ d ^ wrapping_i64(e)
    } with {
        return value => value,
        raise(error, resume) => 4242,
    }
}
";

#[test]
fn vesper_string_and_slice_bodies_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(STRINGS_SLICES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("strings_slices", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "strings_slices: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // The string and slice functions in both builds (and again for
        // the JIT runs off-cross).
        let min_emitted = if cross() { 20 } else { 40 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} string and slice functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A slice's `last` (#2653), whose `Option` the optimize path keeps as
/// its tag and payload words (`aggregates::scalar_enums`, `seq_option`),
/// on `u8`, `u32` and `i64` elements and an empty slice. Unoptimized the
/// `Option` is built in memory and matched there, which stays with the
/// walk.
const SLICE_LAST: &str = "
fn last_or(in xs: Slice[u32]) -> u64 {
    match xs.last() {
        Option::Some(x) => widen_u64(x),
        Option::None => 7,
    }
}
fn last_byte(in xs: Slice[u8]) -> u64 {
    match xs.last() {
        Option::Some(x) => wrapping_mul(widen_u64(x), 3),
        Option::None => 11,
    }
}
fn last_word(in xs: Slice[i64], d: i64) -> i64 {
    match xs.last() {
        Option::Some(x) => wrapping_add(x, d),
        Option::None => d,
    }
}
fn main() -> i64 {
    let mut q: ChunkSeq[u32] = ChunkSeq::new[u32]();
    q.push(70000);
    q.push(5);
    let e: ChunkSeq[u32] = ChunkSeq::new[u32]();
    let mut w: ChunkSeq[i64] = ChunkSeq::new[i64]();
    w.push(-40);
    let s: String = \"hello\";
    let a = last_or(in q.as_slice()) ^ last_or(in e.as_slice());
    let b = last_byte(in s.as_bytes()) ^ last_byte(in \"\".as_bytes());
    let c = last_word(in w.as_slice(), 3);
    wrapping_i64(a ^ wrapping_mul(b, 3)) ^ c
}
";

#[test]
fn vesper_slice_last_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SLICE_LAST);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("slice_last", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "slice_last: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // The three functions optimized (and again for the JIT run
        // off-cross).
        let min_emitted = if cross() { 3 } else { 6 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} slice `last` functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

// String literals (`Codegen::string_literal`): empty, under a word, a
// whole word and longer, read through `len` and `byte_at`.
const STRING_LITERALS: &str = "
fn empty_len() -> u64 {
    \"\".len()
}
fn fresh() -> String {
    \"\"
}
fn named() -> String {
    \"named\"
}
fn short_byte(i: u64) -> u64 eff [Fail[RuntimeError]] {
    widen_u64(\"hey\".byte_at(i))
}
fn word_len(d: u64) -> u64 {
    wrapping_add(\"abcdefgh\".len(), d)
}
fn long_byte(i: u64) -> u64 eff [Fail[RuntimeError]] {
    widen_u64(\"the quick brown fox\".byte_at(i))
}
fn main() -> i64 {
    handle Fail[RuntimeError] in {
        let a = wrapping_add(empty_len(), short_byte(1));
        let b = wrapping_add(word_len(2), long_byte(10));
        let c = short_byte(3);
        let d = wrapping_add(fresh().len(), named().len());
        wrapping_i64(a ^ wrapping_mul(b, 7) ^ c ^ d)
    } with {
        return value => value,
        raise(error, resume) => 4242,
    }
}
";

#[test]
fn vesper_string_literals_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(STRING_LITERALS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("string_literals", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "string_literals: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // The four literal functions in both worlds (and again for the
        // JIT run off-cross).
        let min_emitted = if cross() { 8 } else { 16 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} string literal functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// #2654: struct and tuple patterns (`Codegen::bind_ir` and
/// `pattern_condition` of a product) and enums kept in memory: their
/// constructors, enum locals and results, and constructor arms with and
/// without fields.
const SCALARS_6W: &str = "
copy struct Pt {
    x: i64,
    y: i64,
}
copy enum Shape {
    Dot,
    Rect(i64, i64),
    Tagged(i64, bool)
}
fn span(p: Pt) -> i64 {
    let Pt { x, y } = p;
    wrapping_sub(y, x)
}
fn pick(a: i64, b: bool) -> i64 {
    let t = (a, b);
    match t {
        (v, true) => v,
        (v, false) => wrapping_add(v, 1),
    }
}
fn shape(w: i64, h: i64) -> Shape {
    Rect(w, h)
}
fn area(s: Shape) -> i64 {
    match s {
        Dot => 0,
        Rect(w, h) => wrapping_mul(w, h),
        Tagged(n, b) => if b { n } else { 0 },
    }
}
fn main() -> i64 {
    let p = Pt { x: 3, y: 10 };
    let d = Dot;
    let t = Tagged(9, true);
    wrapping_add(
        wrapping_add(span(p), pick(5, false)),
        wrapping_add(area(shape(6, 7)), wrapping_add(area(d), area(t)))
    )
}
";

#[test]
fn vesper_scalar_bodies_product_patterns_and_enums() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6W);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the #2654 program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6w", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6w: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 4 } else { 8 };
        assert!(
            emitted >= min_emitted,
            "#2654 functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// #2654 slice 2: an instance of a generic struct, a struct joined at a
/// block parameter, and direct calls whose struct or enum result is
/// written through the storage the caller passes (`SRET_CALL`).
const SCALARS_6X: &str = "
copy struct Sealed[T] {
    value: T
}
copy struct Pt {
    x: i64,
    y: i64,
}
copy enum Side {
    Left,
    Right(i64)
}
fn reveal(s: Sealed[u64]) -> u64 {
    let Sealed { value } = s;
    value
}
fn hide(v: u64) -> Sealed[u64] {
    Sealed { value: v }
}
fn corner(c: bool, a: i64) -> Pt {
    let p = if c { Pt { x: a, y: 0 } } else { Pt { x: 0, y: a } };
    p
}
fn side(n: i64) -> Side {
    if n > 0 { Right(n) } else { Left }
}
fn weigh(n: i64) -> i64 {
    let p = corner(n > 2, n);
    match side(n) {
        Left => p.y,
        Right(k) => wrapping_add(k, p.x),
    }
}
fn main() -> i64 {
    let s = hide(41);
    let r = if reveal(s) == 41 { 1 } else { 0 };
    wrapping_add(wrapping_add(weigh(5), weigh(-3)), r)
}
";

#[test]
fn vesper_scalar_bodies_generic_products_joins_and_struct_calls() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6X);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the #2654 slice 2 program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6x", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6x: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 4 } else { 8 };
        assert!(
            emitted >= min_emitted,
            "#2654 slice 2 functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `inout` arguments to `fail_only` callees (#2614), next to struct results
/// of `fail_only` functions built in the result pointer, with checked arithmetic, a partial division and a call of
/// another `fail_only` function raising through the failure record, whose
/// exits return a zero of the pointer type. `grown` lends a local `inout`
/// to the `fail_only` `grow`, so the local keeps a home slot on the
/// optimize path too, and `grow` stores through its own `inout` parameter.
const SRET_FAIL_SOURCE: &str = "
struct Pair {
    a: i64,
    b: u32,
}
struct Trio {
    q: i64,
    r: i64,
    big: bool,
}
fn add(x: i64, y: i64) -> i64 eff [Fail[ArithOverflow]] {
    x + y
}
fn pair_checked(x: i64, y: i64) -> Pair eff [Fail[ArithOverflow]] {
    Pair { a: x * y, b: wrapping_u32(x) ^ 9 }
}
fn trio(x: i64, d: i64) -> Trio eff [Fail[RuntimeError], Fail[ArithOverflow]] {
    let q: i64 = x / d;
    let r: i64 = x % d;
    Trio { q: q + 1, r: r, big: q > 10 }
}
fn relay(x: i64, y: i64) -> Pair eff [Fail[ArithOverflow]] {
    let s: i64 = add(x, y);
    Pair { a: s - 3, b: 4 }
}
fn grow(inout x: i64, by: i64) -> i64 eff [Fail[ArithOverflow]] {
    x = x * by;
    x + 1
}
fn grown(seed: i64) -> Pair eff [Fail[ArithOverflow]] {
    let mut v: i64 = seed;
    let a: i64 = grow(inout v, 3);
    let b: i64 = grow(inout v, 5);
    Pair { a: a + v, b: wrapping_u32(b) }
}
fn total(n: i64) -> i64 eff [Fail[ArithOverflow]] {
    let mut s: i64 = 0;
    let mut i: i64 = 0;
    loop {
        if i >= n {
            break;
        }
        s = add(s, i);
        i = i + 1;
    }
    s
}
fn main() -> i64 {
    handle Fail[ArithOverflow] in {
        handle Fail[RuntimeError] in {
            let p: Pair = pair_checked(total(6), 7);
            let t: Trio = trio(100, 7);
            let z: Trio = trio(1, 0);
            let r: Pair = relay(9223372036854775807, 1);
            let w: Pair = grown(4);
            let o: Pair = grown(4611686018427387904);
            let g: i64 = if t.big { 1 } else { 0 };
            p.a ^ widen_i64(p.b) ^ t.q ^ t.r ^ g ^ z.q ^ r.a ^ w.a ^ widen_i64(w.b) ^ o.a
        } with {
            return value => value,
            raise(error, resume) => 500,
        }
    } with {
        return value => value,
        raise(overflow, resume) => -1,
    }
}
";

#[test]
fn vesper_inout_arguments_to_fail_only_callees_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SRET_FAIL_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = SRET.load(Ordering::Relaxed);
        let total = both("fail_struct_results", &checked.world, true);
        let sret = SRET.load(Ordering::Relaxed) - before;
        eprintln!(
            "fail_struct_results: {}; {sret} struct results emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // `pair_checked`, `trio`, `relay` and `grown` at both optimizer settings,
        // once per comparison (a JIT-running host compares each twice). A
        // cross target may return some in registers instead.
        let min_sret = if cross() {
            MIN_FAIL_SRET / 2
        } else {
            MIN_FAIL_SRET
        };
        assert!(
            sret >= min_sret,
            "only {sret} fail_only struct results came from Vesper (expected >= {min_sret})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `SRET_FAIL_SOURCE`'s four struct results, both settings, both
/// comparisons of a JIT-running host.
const MIN_FAIL_SRET: u64 = 16;

/// An `inout` sequence parameter lent on to a `fail_only` callee: `relay`'s
/// `xs` keeps its home slot once. Its local entry carried `LOCAL_HOME`
/// twice before, so the emitter read it as a product parameter with no
/// address and lent the wrong word (serde's `index::container`, #3105).
const SEQ_PARAM_FAIL_SOURCE: &str = "
enum Oops {
    Big,
}
fn push_checked(p: u64, inout xs: ChunkSeq[u64]) -> Unit eff [Fail[Oops]] {
    if p > 100 {
        Fail::raise(Oops::Big);
    }
    xs.push(p);
}
fn relay(p: u64, inout xs: ChunkSeq[u64]) -> Unit eff [Fail[Oops]] {
    push_checked(p, inout xs);
    push_checked(wrapping_add(p, 1), inout xs);
}
fn main() -> u64 {
    let mut xs = ChunkSeq::new[u64]();
    handle Fail[Oops] in {
        relay(3, inout xs);
        relay(200, inout xs);
        wrapping_add(xs.len(), 100)
    } with {
        return value => value,
        raise(error, resume) => 1000,
    }
}
";

#[test]
fn vesper_inout_sequence_params_to_fail_only_callees_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SEQ_PARAM_FAIL_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("seq_param_fail", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "seq_param_fail: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= MIN_SEQ_PARAM_FAIL_EMITTED,
            "only {emitted} seq_param_fail functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `relay` at both optimizer settings, once per comparison.
const MIN_SEQ_PARAM_FAIL_EMITTED: u64 = 2;

/// A callee whose row names `Isa[Avx2]` beside `Fail`: `fail_only` refuses
/// it (the `Isa` instance has an argument), so `plain_call` has no callee
/// word and the Rust walk expands it inline (`call_function_into`'s
/// `specialized_function` branch, #5108). Resonance's `ramp_tick` calls
/// `v_ramp8` like this.
const INLINE_ISA_SOURCE: &str = "
enum Oops {
    Big,
}
fn stepped(p: u64) -> u64 eff [Isa[Avx2], Fail[Oops]] {
    if p > 100 {
        Fail::raise(Oops::Big);
    }
    wrapping_add(p, 1)
}
fn relay(p: u64) -> u64 eff [Isa[Avx2], Fail[Oops]] {
    wrapping_add(stepped(p), stepped(wrapping_add(p, 1)))
}
fn main() -> u64 {
    handle Fail[Oops] in {
        if Isa::supported[Avx2]() {
            wrapping_add(relay(3), relay(200))
        } else {
            0
        }
    } with {
        return value => value,
        raise(error, resume) => 1000,
    }
}
";

#[test]
fn vesper_inline_isa_callees_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(INLINE_ISA_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("inline_isa", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "inline_isa: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // The floor is 0 until the inline arm lands (#5108); the check
        // stays so that raising the constant enforces it.
        #[allow(clippy::absurd_extreme_comparisons)]
        let enough = emitted >= MIN_INLINE_ISA_EMITTED;
        assert!(
            enough,
            "only {emitted} inline_isa functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `main` and the functions it inlines are emitted from Vesper at both
/// optimizer settings, once per comparison (#5108, #5717).
const MIN_INLINE_ISA_EMITTED: u64 = 4;

/// `INLINE_ISA_SOURCE`'s callees with a slice lent `inout` (resonance's
/// `v_ramp8(inout r: Slice[u32], ..)`, #5108, #5717): the walk binds the
/// parameter to the address of the slice's value, from a whole local or a
/// view with no place.
const INLINE_SLICE_SOURCE: &str = "
enum Oops {
    Big,
}
fn fold(inout xs: Slice[u64], in pan: Slice[u64], k: u64) -> u64 eff [Isa[Avx2], Fail[Oops]] {
    if k > 100 {
        Fail::raise(Oops::Big);
    }
    let ok = xs.try_set(0, wrapping_add(wrapping_add(xs.len(), pan.len()), k));
    if ok { 1 } else { 2 }
}
fn relay(inout xs: Slice[u64], in pan: Slice[u64], k: u64) -> u64 eff [Isa[Avx2], Fail[Oops]] {
    wrapping_add(fold(inout xs, in pan, k), fold(inout xs, in pan, wrapping_add(k, 1)))
}
fn main() -> u64 {
    let mut v = ChunkSeq::new[u64]();
    v.push(5);
    v.push(6);
    let mut q = ChunkSeq::new[u64]();
    q.push(7);
    q.push(8);
    q.push(9);
    handle Fail[Oops] in {
        if Isa::supported[Avx2]() {
            wrapping_add(relay(inout v.as_slice_mut(), in q.as_slice(), 3),
                relay(inout v.as_slice_mut(), in q.as_slice(), 200))
        } else {
            0
        }
    } with {
        return value => value,
        raise(error, resume) => 1000,
    }
}
";

#[test]
fn vesper_inline_slice_callees_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(INLINE_SLICE_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("inline_slice", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "inline_slice: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= MIN_INLINE_SLICE_EMITTED,
            "only {emitted} inline_slice functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `main` at both optimizer settings in the object world, once per
/// comparison (the JIT world keeps the shared empty header with the walk, #5717).
const MIN_INLINE_SLICE_EMITTED: u64 = 2;

/// Source vector lane operations (`Op::Vector`, §14.3) in plain bodies
/// (#5108): functions whose row is only `Isa[P]` are compiled once, so the
/// hook plans them whole. Each operation is `numeric::VECTOR`'s request;
/// every shape (one, two and four 128-bit chunks) and every family of
/// intrinsics appears.
const VECTOR_LANES: &str = "
fn lane_sum(a: u32, b: u32) -> u32 eff [Isa[Baseline128]] {
    let x = Vec::splat[u32, 4](a);
    let y = Vec::splat[u32, 4](b);
    Vec::reduce_add(Vec::add(Vec::mul(x, y), x))
}
fn pick(a: u32, b: u32) -> u32 eff [Isa[Baseline128]] {
    let x = Vec::splat[u32, 4](a);
    let y = Vec::splat[u32, 4](b);
    let m = Vec::lt(x, y);
    Vec::reduce_add(Vec::select(m, x, y))
}
fn floats(a: f32, b: f32) -> f32 eff [Isa[Baseline128]] {
    let x = Vec::splat[f32, 4](a);
    let y = Vec::splat[f32, 4](b);
    let z = Vec::sub(Vec::mul(x, y), Vec::from_bits(Vec::to_bits(x)));
    Vec::reduce_add(z)
}
fn words(a: u64, b: u64) -> u64 eff [Isa[Baseline128]] {
    let x = Vec::splat[u64, 2](a);
    let y = Vec::from[u64, 2](b, wrapping_add(b, 1));
    let lo = Vec::min(x, y);
    let hi = Vec::max(x, y);
    let mixed = Vec::xor(Vec::or(lo, hi), Vec::and(x, y));
    let shifted = Vec::shr(Vec::shl(mixed, 3), 1);
    wrapping_add(Vec::reduce_add(shifted), Vec::extract(Vec::not(shifted), 1))
}
fn bytes(a: u8) -> u64 eff [Isa[Baseline128]] {
    let x = Vec::splat[u8, 16](a);
    let y = Vec::saturating_add(x, Vec::splat[u8, 16](200));
    let z = Vec::saturating_sub(y, Vec::splat[u8, 16](30));
    let m = Mask::and(Vec::gt(z, x), Mask::not(Vec::eq(z, y)));
    let n = Mask::or(m, Mask::active[u8, 16](2, 9));
    let o = Mask::xor(n, Vec::ne(x, y));
    wrapping_add(
        wrapping_add(Mask::bitmask(o), Mask::count(n)),
        wrapping_add(
            if Mask::any(m) { 1 } else { 0 },
            if Mask::all(Vec::le(x, y)) { 2 } else { 0 }
        )
    )
}
fn signed(a: i64) -> u64 eff [Isa[Baseline128]] {
    let x = Vec::from[i64, 2](a, wrapping_sub(0, a));
    let y = Vec::shr(x, 2);
    wrapping_add(Mask::bitmask(Vec::ge(y, x)), wrapping_u64(Vec::extract(y, 1)))
}
fn lanes(a: f32) -> f32 eff [Isa[Baseline128]] {
    let x = Vec::from[f32, 4](a, 2.0, 3.0, 4.0);
    let y = Vec::mul_add(Vec::sqrt(x), Vec::abs(Vec::neg(x)), x);
    let z = Vec::shuffle(Vec::replace(y, 2, a), 3, 2, 1, 0);
    Vec::extract(z, 0) + Vec::reduce_add(Vec::div(z, x))
}
fn doubles(a: f64) -> f64 eff [Isa[Baseline128]] {
    let x = Vec::splat[f64, 2](a);
    let y = Vec::add(Vec::mul(x, x), Vec::splat[f64, 2](0.5));
    Vec::reduce_add(Vec::max(y, x))
}
fn wide8(a: u32) -> u32 eff [Isa[Avx2]] {
    let x = Vec::splat[u32, 8](a);
    let y = Vec::add(x, Vec::from[u32, 8](1, 2, 3, 4, 5, 6, 7, 8));
    Vec::reduce_add(Vec::select(Vec::gt(y, x), y, x))
}
fn wide16(a: f32) -> f32 eff [Isa[Avx512]] {
    let x = Vec::splat[f32, 16](a);
    Vec::reduce_add(Vec::mul(x, x))
}
fn bytes64(a: u8) -> u64 eff [Isa[Avx512]] {
    Mask::count(Vec::eq(Vec::splat[u8, 64](a), Vec::splat[u8, 64](7)))
}
fn converted(a: f32) -> f32 eff [Isa[Avx2]] {
    let x = Vec::from[f32, 4](a, 1.5, 2.5, 3.5);
    let d = Vec::widen_f64(x);
    Vec::reduce_add(Vec::nearest_f32(Vec::add(d, d)))
}
fn text(a: u64) -> u64 eff [Isa[Baseline128]] {
    let v = Vec::load_masked[u8, 16](\"needle in a haystack\", a);
    let n = Mask::count(Mask::in_bounds[u8, 16](\"abc\", a));
    wrapping_add(n, widen_u64(Vec::extract(v, 1)))
}
fn main() -> u64 {
    if Isa::supported[Baseline128]() {
        let mut r: u64 = wrapping_add(
            wrapping_add(widen_u64(lane_sum(3, 5)), widen_u64(pick(7, 2))),
            widen_u64(to_bits_f32(floats(1.5, 2.5)))
        );
        r = wrapping_add(r, words(5, 9));
        r = wrapping_add(r, bytes(40));
        r = wrapping_add(r, signed(-12));
        r = wrapping_add(r, widen_u64(to_bits_f32(lanes(3.0))));
        r = wrapping_add(r, to_bits_f64(doubles(1.25)));
        r = wrapping_add(r, text(2));
        if Isa::supported[Avx2]() {
            r = wrapping_add(r, widen_u64(to_bits_f32(converted(2.5))));
            r = wrapping_add(r, widen_u64(wide8(4)));
        }
        if Isa::supported[Avx512]() {
            r = wrapping_add(r, widen_u64(to_bits_f32(wide16(1.5))));
            r = wrapping_add(r, bytes64(7));
        }
        r
    } else {
        0
    }
}
";

const VECTOR_SLICES: &str = "
fn load_words(in s: Slice[u32], at: u64) -> u32 eff [Isa[Baseline128]] {
    Vec::reduce_add(Vec::load_masked[u32, 4](s, at))
}
fn load_bytes(in s: Slice[u8], at: u64) -> u64 eff [Isa[Baseline128]] {
    widen_u64(Vec::extract(Vec::load_masked[u8, 16](s, at), 3))
}
fn load_longs(in s: Slice[u64], at: u64) -> u64 eff [Isa[Baseline128]] {
    Vec::reduce_add(Vec::load_masked[u64, 2](s, at))
}
fn load_floats(in s: Slice[f32], at: u64) -> f32 eff [Isa[Baseline128]] {
    Vec::reduce_add(Vec::load_masked[f32, 4](s, at))
}
fn load_doubles(in s: Slice[f64], at: u64) -> f64 eff [Isa[Baseline128]] {
    Vec::reduce_add(Vec::load_masked[f64, 2](s, at))
}
fn load_wide(in s: Slice[u32], at: u64) -> u32 eff [Isa[Avx2]] {
    Vec::reduce_add(Vec::load_masked[u32, 8](s, at))
}
fn load_chunks(in s: ChunkSeq[u32], at: u64) -> u32 eff [Isa[Baseline128]] {
    Vec::reduce_add(Vec::load_masked[u32, 4](s, at))
}
fn store_words(inout s: Slice[u32], at: u64, v: u32) eff [Isa[Baseline128]] {
    Vec::store_masked(inout s, at, Vec::splat[u32, 4](v));
}
fn store_bytes(inout s: Slice[u8], at: u64, v: u8) eff [Isa[Baseline128]] {
    Vec::store_masked(inout s, at, Vec::add(Vec::splat[u8, 16](v), Vec::from[u8, 16](1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16)));
}
fn store_floats(inout s: Slice[f32], at: u64, v: f32) eff [Isa[Baseline128]] {
    Vec::store_masked(inout s, at, Vec::splat[f32, 4](v));
}
fn store_chunks(inout s: ChunkSeq[u64], at: u64, v: u64) eff [Isa[Baseline128]] {
    Vec::store_masked(inout s, at, Vec::splat[u64, 2](v));
}
fn checked_load(in s: Slice[u32], at: u64) -> u32 eff [Isa[Baseline128]] {
    handle Fail[RuntimeError] in {
        Vec::reduce_add(Vec::load[u32, 4](s, at))
    } with {
        return value => value,
        raise(error, resume) => 77,
    }
}
fn checked_store(inout s: Slice[u32], at: u64, v: u32) -> u32 eff [Isa[Baseline128]] {
    handle Fail[RuntimeError] in {
        Vec::store(inout s, at, Vec::splat[u32, 4](v));
        1
    } with {
        return value => value,
        raise(error, resume) => 88,
    }
}
fn checked_floats(in s: Slice[f32], at: u64) -> f32 eff [Isa[Baseline128]] {
    handle Fail[RuntimeError] in {
        Vec::reduce_add(Vec::load[f32, 4](s, at))
    } with {
        return value => value,
        raise(error, resume) => 0.5,
    }
}
fn main() -> u64 {
    if Isa::supported[Baseline128]() {
        let mut w: ChunkSeq[u32] = ChunkSeq::new[u32]();
        let mut b: ChunkSeq[u8] = ChunkSeq::new[u8]();
        let mut l: ChunkSeq[u64] = ChunkSeq::new[u64]();
        let mut f: ChunkSeq[f32] = ChunkSeq::new[f32]();
        let mut d: ChunkSeq[f64] = ChunkSeq::new[f64]();
        for i in 0..11 {
            w.push(wrapping_add(widen_u32(wrapping_u8(i)), 100));
            b.push(wrapping_u8(wrapping_add(i, 40)));
            l.push(wrapping_add(i, 5000));
            f.push(1.5);
            d.push(2.5);
        }
        let mut r: u64 = 0;
        for at in 0..13 {
            r = wrapping_add(r, widen_u64(load_words(in w.as_slice(), at)));
            r = wrapping_add(r, load_bytes(in b.as_slice(), at));
            r = wrapping_add(r, load_longs(in l.as_slice(), at));
            r = wrapping_add(r, widen_u64(to_bits_f32(load_floats(in f.as_slice(), at))));
            r = wrapping_add(r, to_bits_f64(load_doubles(in d.as_slice(), at)));
            r = wrapping_add(r, widen_u64(load_chunks(in w, at)));
            r = wrapping_add(r, widen_u64(checked_load(in w.as_slice(), at)));
            r = wrapping_add(r, widen_u64(to_bits_f32(checked_floats(in f.as_slice(), at))));
        }
        for at in 0..13 {
            store_words(inout w.as_slice_mut(), at, 9);
            store_bytes(inout b.as_slice_mut(), at, 3);
            store_floats(inout f.as_slice_mut(), at, 7.5);
            store_chunks(inout l, at, 6);
            r = wrapping_add(r, widen_u64(checked_store(inout w.as_slice_mut(), at, 4)));
        }
        for at in 0..11 {
            r = wrapping_add(r, widen_u64(load_words(in w.as_slice(), at)));
            r = wrapping_add(r, load_bytes(in b.as_slice(), at));
            r = wrapping_add(r, load_longs(in l.as_slice(), at));
            r = wrapping_add(r, widen_u64(to_bits_f32(load_floats(in f.as_slice(), at))));
        }
        if Isa::supported[Avx2]() {
            r = wrapping_add(r, widen_u64(load_wide(in w.as_slice(), 6)));
        }
        r
    } else {
        0
    }
}
";

const MIN_VECTOR_SLICES_EMITTED: u64 = 28;
// The fixture's functions that the hook must emit (`load_wide` needs AVX2,
// which the host may lack).
const VECTOR_SLICE_FUNCTIONS: [&str; 14] = [
    "load_words",
    "load_bytes",
    "load_longs",
    "load_floats",
    "load_doubles",
    "load_chunks",
    "store_words",
    "store_bytes",
    "store_floats",
    "store_chunks",
    "checked_load",
    "checked_store",
    "checked_floats",
    "main",
];

#[test]
fn vesper_vector_slices_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(VECTOR_SLICES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        EMITTED_NAMES.with(|names| names.borrow_mut().clear());
        let total = both("vector_slices", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        let names = EMITTED_NAMES.with(|names| names.take());
        for name in VECTOR_SLICE_FUNCTIONS {
            assert!(
                names.iter().any(|emitted| emitted == name),
                "{name} did not come from Vesper: {names:?}"
            );
        }
        eprintln!(
            "vector_slices: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert!(
            emitted >= MIN_VECTOR_SLICES_EMITTED,
            "only {emitted} vector_slices functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

#[test]
fn vesper_vector_lanes_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(VECTOR_LANES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("vector_lanes", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "vector_lanes: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert!(
            emitted >= MIN_VECTOR_LANES_EMITTED,
            "only {emitted} vector_lanes functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// The 14 functions of `VECTOR_LANES` at both optimizer settings.
const MIN_VECTOR_LANES_EMITTED: u64 = 28;

/// Foreign (`.vsys`) calls in plain bodies (#2751): `Ffi[Lib]` rows are
/// passive for the frame, and a foreign operation is a direct call of its
/// import symbol.
const FFI_VSYS: &str = r#"sys library Probe (
    target = "@TARGET@", abi = "@ABI@",
    link = "static", name = "probe", artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000"
) {
    linear extern type Ctx;
    fn probe_sum(a: u32, b: u64) -> ForeignVal[u32];
    fn probe_word(x: u64) -> ForeignVal[u64];
    fn probe_byte(x: u8) -> ForeignVal[u16];
    fn probe_signed(x: i64) -> ForeignVal[i32];
    fn probe_unit(x: u64, f: bool) -> ForeignVal[Unit];
    fn probe_new() -> ForeignVal[Option[Ctx]];
    fn probe_use(inout c: Ctx, x: u32) -> ForeignVal[u32];
    fn probe_peek(in c: Ctx) -> ForeignVal[u64];
    fn probe_free(sink c: Ctx) -> ForeignVal[Unit];
    fn probe_len(nocapture in b: CSlice[u8]) -> ForeignVal[u64];
    fn probe_fill(nocapture inout b: CSlice[u8], x: u8) -> ForeignVal[Unit];
    fn probe_words(nocapture in w: CSlice[u32], n: u64) -> ForeignVal[u32];
    callback Step(a: u64, b: u32) -> ForeignVal[u64];
    fn probe_step() -> ForeignVal[Option[Step]];
    fn probe_name(nocapture in name: CStr) -> ForeignVal[u64];
    fn probe_find(nocapture in name: CStr) -> ForeignVal[Option[Step]];
    fn probe_errno(x: i32) -> ForeignVal[i32] errno;
    fn probe_errno_word(x: u64) -> ForeignVal[i64] errno;
    fn probe_open(nocapture in name: CStr, x: i32) -> ForeignVal[i32] errno;
    fn probe_vary(a: u32, ..., b: u64) -> ForeignVal[u32];
    fn probe_control(fd: i32, cmd: i32, ..., arg: i64) -> ForeignVal[i32] errno;
    wire struct Words {
        w0: u64, w1: u64, w2: u64
    }
    fn probe_stat(fd: i32, nocapture inout st: Words) -> ForeignVal[i32] errno;
    fn probe_look(nocapture in st: Words) -> ForeignVal[u64];
    fn probe_put(fd: i32, nocapture in buf: CSlice[u8]) -> ForeignVal[i64] errno;
}
"#;

const FFI_SOURCE: &str = "
copy struct Tag {
    id: u32
}
fn tagged(t: Tag, b: u64) -> u32 eff [Ffi[Probe]] {
    Probe::probe_sum(t.id, b)
}
fn sum(a: u32, b: u64) -> u32 eff [Ffi[Probe]] {
    Probe::probe_sum(a, b)
}
fn word(x: u64) -> u64 eff [Ffi[Probe]] {
    Probe::probe_word(x)
}
fn small(x: u8) -> u16 eff [Ffi[Probe]] {
    Probe::probe_byte(x)
}
fn signed(y: i64) -> i32 eff [Ffi[Probe]] {
    Probe::probe_signed(y)
}
fn twice(x: u64) -> u64 eff [Ffi[Probe]] {
    let y = word(x);
    word(wrapping_add(y, 1))
}
fn unit(x: u64) -> u64 eff [Ffi[Probe]] {
    Probe::probe_unit(x, true);
    x
}
fn use_ctx(inout c: Ctx, x: u32) -> u32 eff [Ffi[Probe]] {
    Probe::probe_use(inout c, x)
}
fn peek(in c: Ctx) -> u64 eff [Ffi[Probe]] {
    Probe::probe_peek(in c)
}
fn close(sink c: Ctx) -> u64 eff [Ffi[Probe]] {
    Probe::probe_free(sink c);
    0
}
fn blen(in b: Slice[u8]) -> u64 eff [Ffi[Probe]] {
    Probe::probe_len(in b)
}
fn blen_text() -> u64 eff [Ffi[Probe]] {
    Probe::probe_len(in \"text\".as_bytes())
}
fn words(in w: Slice[u32], n: u64) -> u32 eff [Ffi[Probe]] {
    Probe::probe_words(in w, n)
}
fn fill(inout b: Slice[u8]) eff [Ffi[Probe]] {
    Probe::probe_fill(inout b, 7);
}
fn fill_part(inout b: Slice[u8], from: u64) eff [Ffi[Probe]] {
    let mut t: ChunkSeq[u8] = ChunkSeq::new[u8]();
    t.push(9);
    let end = b.len();
    if t.len() != 0 {
        Probe::probe_fill(inout b[from..end], 9);
    }
}
fn opened() -> bool eff [Ffi[Probe]] {
    match Probe::probe_new() {
        Some(c) => {
            Probe::probe_free(sink c);
            true
        },
        None => false,
    }
}
fn stepped(f: Step, a: u64) -> u64 eff [Ffi[Probe]] {
    Probe::Step(f, a, 3)
}
fn step_once(a: u64) -> u64 eff [Ffi[Probe]] {
    match Probe::probe_step() {
        Some(f) => stepped(f, a),
        None => a,
    }
}
fn named(in s: Str) -> u64 eff [Ffi[Probe]] {
    match Probe::probe_name(in s.as_bytes()) {
        Result::Ok(n) => n,
        Result::Err(_) => 0,
    }
}
fn find_step(in s: Str) -> Option[Step] eff [Ffi[Probe]] {
    match Probe::probe_find(in s.as_bytes()) {
        Result::Ok(f) => f,
        Result::Err(_) => Option::None,
    }
}
fn status(x: i32) -> u32 eff [Ffi[Probe]] {
    let (r, e) = Probe::probe_errno(x);
    if r < 0 { e } else { 0 }
}
fn moved(x: u64) -> i64 eff [Ffi[Probe]] {
    let (n, e) = Probe::probe_errno_word(x);
    if e == 4 { -1 } else { n }
}
fn opens(in s: Str, x: i32) -> u32 eff [Ffi[Probe]] {
    match Probe::probe_open(in s.as_bytes(), x) {
        Result::Ok((fd, e)) => if fd < 0 { e } else { 0 },
        Result::Err(_) => 7,
    }
}
fn varied(a: u32, b: u64) -> u32 eff [Ffi[Probe]] {
    Probe::probe_vary(a, b)
}
fn controlled(fd: i32, arg: i64) -> i32 eff [Ffi[Probe]] {
    let (r, e) = Probe::probe_control(fd, 4, arg);
    if e == 4 { -1 } else { r }
}
fn new_words() -> Words {
    Words { w0: 0, w1: 0, w2: 0 }
}
fn stat_of(fd: i32) -> u64 eff [Ffi[Probe]] {
    let mut st = new_words();
    let (r, _) = Probe::probe_stat(fd, inout st);
    if r < 0 {
        return 0;
    }
    st.w1
}
fn looked() -> u64 eff [Ffi[Probe]] {
    let st = new_words();
    Probe::probe_look(in st)
}
fn put_once(fd: i32, in data: Slice[u8]) -> i64 eff [Ffi[Probe]] {
    let end = data.len();
    let (n, _e) = Probe::probe_put(fd, in data[1..end]);
    n
}
fn main() -> u64 eff [Ffi[Probe]] {
    let _pt = put_once(2, in \"xy\".as_bytes());
    let _tg = tagged(Tag { id: 7 }, 8);
    let _sa = stat_of(5);
    let _lk = looked();
    let _va = varied(1, 2);
    let _ct = controlled(3, 4);
    let _er = status(3);
    let _mv = moved(4);
    let _op = opens(in \"f\", 5);
    let _st = step_once(9);
    let _nm = named(in \"name\");
    let _fs = find_step(in \"step\");
    let mut v: ChunkSeq[u8] = ChunkSeq::new[u8]();
    v.push(1);
    fill(inout v.as_slice_mut());
    v.push(3);
    v.push(4);
    fill_part(inout v.as_slice_mut(), 1);
    let mut ws: ChunkSeq[u32] = ChunkSeq::new[u32]();
    ws.push(2);
    let n = words(in ws.as_slice(), 1);
    let l = wrapping_add(blen(in \"abc\".as_bytes()), wrapping_add(blen_text(), blen(in v.as_slice())));
    let s = sum(1, 2);
    let t = twice(3);
    let u = unit(4);
    let v = small(5);
    let w = signed(-6);
    let _o = opened();
    match Probe::probe_new() {
        Some(c) => {
            let mut c = c;
            let k = use_ctx(inout c, s);
            let p = peek(in c);
            let _z = close(sink c);
            wrapping_add(wrapping_add(t, u), wrapping_add(wrapping_add(p, l), widen_u64(wrapping_add(k, n))))
        },
        None => 0,
    }
}
";

fn ffi_abi(target: &str) -> &'static str {
    match target {
        "x86_64-unknown-linux-gnu" => "sysv64",
        "x86_64-pc-windows-msvc" => "win64",
        "aarch64-apple-darwin" => "darwin64",
        _ => "aapcs64",
    }
}

/// Builds `entry` of a foreign program with its call plan in place.
fn build_ffi(
    checked: &vesper::ffi_lowering::ForeignChecked,
    entry: &str,
    target: &'static str,
    optimize: bool,
) -> Result<Build, String> {
    checked
        .with_lowering(Some(target), |w| {
            vesper::native::object_with_options(w, entry, Some(target), optimize)
        })
        .map(|(object, clif)| Build {
            clif: split_clif(&clif),
            object,
        })
        .map_err(|e| e.to_string())
}

/// Builds `source` over the library `vsys` (its `@TARGET@` and `@ABI@`
/// filled in) with and without the body hook at both optimizer settings:
/// the differences and the bodies that came from Vesper.
fn foreign_bodies(vsys: &str, source: &str, label: &str) -> (Diff, u64) {
    // Compile the planner and hook first: their own compile would
    // replace the foreign-call plan the builds below install.
    vesper();
    let target = body_target();
    let vsys = vsys
        .replace("@TARGET@", target)
        .replace("@ABI@", ffi_abi(target));
    let mut imports = vesper::ffi_lowering::Imports::new();
    imports
        .add(&vsys, vesper::ffi_lowering::Handler::Direct)
        .expect("the library imports");
    let checked = vesper::ffi_lowering::check_source(source, &imports).unwrap_or_else(|e| {
        panic!(
            "the {label} program does not check: {e} {:?}",
            e.diagnostics
        )
    });
    checked_bodies(&checked, "main", label)
}

/// The triple `checked_bodies` and `foreign_bodies` build their objects
/// for: the job's cross target, else the host's, the triple `plan_of`
/// reads the foreign-call facts for (an errno read is `__errno_location`
/// on Linux but `GetLastError` on Windows), else Linux x86-64.
fn body_target() -> &'static str {
    target().or_else(host_target).unwrap_or(DEFAULT_BODY_TARGET)
}

/// `body_target` on a host with no known triple.
const DEFAULT_BODY_TARGET: &str = "x86_64-unknown-linux-gnu";

/// Builds `checked` from `entry` with and without the body hook at both
/// optimizer settings: the differences and the bodies that came from
/// Vesper.
fn checked_bodies(
    checked: &vesper::ffi_lowering::ForeignChecked,
    entry: &str,
    label: &str,
) -> (Diff, u64) {
    vesper();
    let target = body_target();
    let mut total = Diff::default();
    let before = EMITTED.load(Ordering::Relaxed);
    for optimize in [true, false] {
        PLAN.with(|p| *p.borrow_mut() = None);
        let rust = build_ffi(checked, entry, target, optimize);
        let hooked =
            codegen_swap::with_hooks(hooks(), || build_ffi(checked, entry, target, optimize));
        let (r, h) = (rust.expect("rust build"), hooked.expect("hooked build"));
        let mut d = Diff {
            worlds: 1,
            functions: r.clif.len(),
            ..Diff::default()
        };
        for (key, text) in &r.clif {
            match h.clif.get(key) {
                Some(t) if t == text => {}
                Some(t) => d
                    .clif
                    .push((label.into(), key.clone(), first_difference(text, t))),
                None => d.clif.push((label.into(), key.clone(), "missing".into())),
            }
        }
        if r.object != h.object {
            d.objects.push(format!("{label} (optimize {optimize})"));
        }
        total.add(d);
    }
    (total, EMITTED.load(Ordering::Relaxed) - before)
}

#[test]
fn nullable_wide_string_body_matches_rust() {
    big_stack(|| {
        let fixture = check_harness::repo()
            .join("crates/vesper-port-harness/tests/stage2_executable/vsys_wide_result");
        let vsys = std::fs::read_to_string(fixture.join("wide.vsys")).unwrap();
        let source = std::fs::read_to_string(fixture.join("src/main.ves")).unwrap();
        EMITTED_NAMES.with(|names| names.borrow_mut().clear());
        let (diff, _) = foreign_bodies(&vsys, &source, "nullable wide string");
        // Both optimizer settings must emit the function that copies the C result.
        let names = EMITTED_NAMES.with(|names| names.take());
        assert_eq!(
            names.iter().filter(|name| *name == "read_wide").count(),
            diff.worlds,
            "emitted {names:?}"
        );
        assert!(diff.is_clean(), "{}", diff.summary());
    });
}

#[test]
fn stage2_shipping_fixture_bodies_match_rust() {
    big_stack(|| {
        let fixtures =
            check_harness::repo().join("crates/vesper-port-harness/tests/stage2_executable");
        for (fixture, functions) in [
            ("nested_sequence_handles", &["element", "total"][..]),
            ("sequence_last", &["scalar", "chunk_pair", "slice_pair"][..]),
            ("sequence_truncate_drop", &["trim", "trim_rows"][..]),
            (
                "sequence_try_set_drop",
                &["set_number", "set_row", "set_text", "set_view"][..],
            ),
            ("aggregate_text_equality", &["same", "different"][..]),
        ] {
            let source =
                std::fs::read_to_string(fixtures.join(fixture).join("src/main.ves")).unwrap();
            let parsed = vesper::parser::parse(&source);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            for optimize in [true, false] {
                PLAN.with(|plan| *plan.borrow_mut() = None);
                EMITTED_NAMES.with(|names| names.borrow_mut().clear());
                let diff = compare(fixture, &checked.world, "main", hooks(), optimize, false);
                let names = EMITTED_NAMES.with(|names| names.take());
                for function in functions {
                    assert!(
                        names.iter().any(|name| name == function),
                        "{function} declined with optimize={optimize}; emitted {names:?}"
                    );
                }
                assert!(diff.is_clean(), "optimize={optimize}: {}", diff.summary());
            }
        }
    });
}

#[test]
fn c_string_list_body_matches_rust() {
    big_stack(|| {
        let fixture = check_harness::repo()
            .join("crates/vesper-port-harness/tests/stage2_executable/vsys_cstr_list");
        let vsys = std::fs::read_to_string(fixture.join("lists.vsys")).unwrap();
        let source = std::fs::read_to_string(fixture.join("src/main.ves")).unwrap();
        EMITTED_NAMES.with(|names| names.borrow_mut().clear());
        let (diff, _) = foreign_bodies(&vsys, &source, "C string lists");
        let names = EMITTED_NAMES.with(|names| names.take());
        assert_eq!(
            names.iter().filter(|name| *name == "main").count(),
            diff.worlds,
            "emitted {names:?}"
        );
        assert!(diff.is_clean(), "{}", diff.summary());
    });
}

#[test]
fn vesper_bodies_with_foreign_calls_match() {
    big_stack(|| {
        let (total, emitted) = foreign_bodies(FFI_VSYS, FFI_SOURCE, "ffi");
        eprintln!(
            "foreign bodies: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert_eq!(total.worlds, 2, "{}", total.summary());
        assert!(
            emitted >= MIN_FOREIGN_BODIES,
            "only {emitted} foreign bodies came from Vesper (expected >= {MIN_FOREIGN_BODIES})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Floats and validated results in foreign calls (#6912): floating-point
/// arguments and results (spilled past the registers too), validated `bool`
/// and wire enum results (an enum argument is copied, as `foreign_perform`
/// does), a non-null handle result, and an `errno` pair around a validated
/// result.
const FFI_VALUES_VSYS: &str = r#"sys library Values (
    target = "@TARGET@", abi = "@ABI@",
    link = "static", name = "values",
    artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000"
) {
    enum State: u32 { Idle = 3, Busy = 4, Done = 5 }
    affine extern type Cell;
    fn mix(a: f64, n: i32, b: f32) -> ForeignVal[f64];
    fn sum10(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64, g: f64, h: f64, i: f64, j: f64) -> ForeignVal[f64];
    fn half(x: f32) -> ForeignVal[f32];
    fn flip(b: bool) -> ForeignVal[bool];
    fn flip_errno(b: bool) -> ForeignVal[bool] errno;
    fn next(s: State) -> ForeignVal[State];
    fn make(v: u64) -> ForeignVal[NonNull[Cell]];
    fn get(in c: Cell) -> ForeignVal[u64];
}
"#;

const FFI_VALUES_SOURCE: &str = r#"
pub fn floats() -> u64 eff [Ffi[Values]] {
    let a = to_bits_f64(Values::mix(1.5, 4, 0.25));
    let b = to_bits_f64(Values::sum10(1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5));
    wrapping_add(a, wrapping_add(b, widen_u64(to_bits_f32(Values::half(3.0)))))
}

pub fn bools() -> u64 eff [Ffi[Values]] {
    let a = match Values::flip(true) {
        Result::Ok(b) => if b { 1 } else { 2 },
        Result::Err(e) => wrapping_add(e.raw, 100),
    };
    let (r, _) = Values::flip_errno(false);
    let b = match r {
        Result::Ok(b) => if b { 10 } else { 20 },
        Result::Err(_) => 30,
    };
    wrapping_add(a, b)
}

pub fn enums() -> u64 eff [Ffi[Values]] {
    let a = match Values::next(State::Idle) {
        Result::Ok(State::Busy) => 10,
        Result::Ok(_) => 20,
        Result::Err(e) => wrapping_add(e.raw, 300),
    };
    let s = State::Done;
    let b = match Values::next(s) {
        Result::Ok(_) => 1,
        Result::Err(_) => 2,
    };
    wrapping_add(a, b)
}

pub fn handles() -> u64 eff [Ffi[Values]] {
    let c = Values::make(41);
    wrapping_add(Values::get(in c), 1)
}

pub fn main() -> u64 eff [Ffi[Values]] {
    wrapping_add(wrapping_add(floats(), bools()), wrapping_add(enums(), handles()))
}
"#;

/// The five functions of `FFI_VALUES_SOURCE` at both optimizer settings.
const MIN_FFI_VALUES_EMITTED: u64 = 10;

#[test]
fn vesper_foreign_floats_and_validated_results_match() {
    big_stack(|| {
        let (total, emitted) = foreign_bodies(FFI_VALUES_VSYS, FFI_VALUES_SOURCE, "ffi_values");
        eprintln!(
            "foreign values: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert_eq!(total.worlds, 2, "{}", total.summary());
        assert!(
            emitted >= MIN_FFI_VALUES_EMITTED,
            "only {emitted} foreign value bodies came from Vesper (expected >= {MIN_FFI_VALUES_EMITTED})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Pointers to wire structs and nullable scalars (#6912): a struct marshalled
/// through a buffer in its C layout (big-endian, narrow, signed, byte-array
/// and nested fields; `in`, `inout` and `out`), and an `Option` of a scalar
/// passed as `NULL` or a scratch word.
const FFI_POINTERS_VSYS: &str = r#"sys library Ptrs (
    target = "@TARGET@", abi = "@ABI@",
    link = "static", name = "ptrs",
    artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000"
) {
    wire struct Pair { lo: u32, hi: u32 }
    wire struct Hdr { magic: u32be, version: u8, tag: ByteArray[3], length: u64 }
    wire struct Inner { a: i16, b: i8, gap: ZeroPad[1] }
    wire struct Outer { id: u32be, inner: Inner, last: u64 }
    wire struct Overlapped { internal: u64, internal_high: u64, offset: u32, offset_high: u32, event: u64 }
    fn split(value: u64, nocapture out out: Pair) -> ForeignVal[i32];
    fn hdr_sum(nocapture in h: Hdr) -> ForeignVal[u64];
    fn hdr_bump(nocapture inout h: Hdr) -> ForeignVal[Unit];
    fn outer_bump(nocapture inout o: Outer) -> ForeignVal[Unit];
    fn opt_get(nocapture in p: Option[u32]) -> ForeignVal[u32];
    fn opt_bump(nocapture inout p: Option[u32]) -> ForeignVal[Unit];
    fn opt_narrow(nocapture inout p: Option[i16]) -> ForeignVal[Unit];
    fn pairs(nocapture inout ps: CSlice[Pair]) -> ForeignVal[Unit];
    fn hdrs(nocapture in hs: CSlice[Hdr]) -> ForeignVal[u64];
    fn wide(nocapture inout xs: CSlice[i16]) -> ForeignVal[Unit];
    fn maybe(nocapture inout xs: Option[CSlice[u32]]) -> ForeignVal[u32];
    // Win32's `LockFileEx` shape: five words and an `inout` wire struct,
    // returning a `(value, OS error)` pair.
    fn lock(h: u64, flags: u32, reserved: u32, low: u32, high: u32, nocapture inout o: Overlapped) -> ForeignVal[i32] errno;
}
"#;

const FFI_POINTERS_SOURCE: &str = r#"
pub fn structs() -> u64 eff [Ffi[Ptrs]] {
    let mut pair = Pair { lo: 0, hi: 0 };
    let ok = Ptrs::split(77309411333, inout pair);
    let mut h = Hdr { magic: 16909060, version: 5, tag: (1, 2, 3), length: 1000 };
    let sum = Ptrs::hdr_sum(in h);
    Ptrs::hdr_bump(inout h);
    let (t0, _, t2) = h.tag;
    let mut o = Outer { id: 7, inner: Inner { a: -2, b: 3 }, last: 9 };
    Ptrs::outer_bump(inout o);
    let high = wrapping_add(widen_u64(pair.lo), widen_u64(pair.hi));
    let low = wrapping_add(widen_u64(h.magic), widen_u64(h.version));
    let tags = wrapping_add(widen_u64(t0), widen_u64(t2));
    let nested = wrapping_add(widen_u64(o.id), o.last);
    wrapping_add(wrapping_add(high, low), wrapping_add(wrapping_add(tags, nested), wrapping_add(sum, h.length)))
}

pub fn options() -> u64 eff [Ffi[Ptrs]] {
    let mut p: Option[u32] = Some(41);
    let mut q: Option[u32] = None;
    let mut r: Option[i16] = Some(-5);
    let x = Ptrs::opt_get(in p);
    let y = Ptrs::opt_get(in q);
    Ptrs::opt_bump(inout p);
    Ptrs::opt_bump(inout q);
    Ptrs::opt_narrow(inout r);
    let after: u32 = match p {
        Some(v) => v,
        None => 0,
    };
    let gone: u64 = match q {
        Some(_) => 1,
        None => 2,
    };
    wrapping_add(widen_u64(wrapping_add(x, y)), wrapping_add(widen_u64(after), gone))
}

pub fn slices() -> u64 eff [Ffi[Ptrs]] {
    let mut ps = (Pair { lo: 1, hi: 2 }, Pair { lo: 3, hi: 4 });
    Ptrs::pairs(inout ps);
    let hs = (
        Hdr { magic: 1, version: 2, tag: (3, 4, 5), length: 6 },
        Hdr { magic: 7, version: 8, tag: (9, 1, 2), length: 3 },
    );
    let total = Ptrs::hdrs(in hs);
    let mut xs: (i16, i16, i16) = (-1, 2, -3);
    Ptrs::wide(inout xs);
    let mut ys: Option[(u32, u32)] = Some((5, 6));
    let mut zs: Option[(u32, u32)] = None;
    let a = Ptrs::maybe(inout ys);
    let b = Ptrs::maybe(inout zs);
    let (p0, p1) = ps;
    let (x0, _, x2) = xs;
    let low = wrapping_add(widen_u64(p0.lo), widen_u64(p1.hi));
    let high = wrapping_add(widen_u64(a), widen_u64(b));
    let sign: u64 = if wrapping_add(x0, x2) < 0 { 1 } else { 2 };
    wrapping_add(wrapping_add(low, total), wrapping_add(high, sign))
}

pub fn locking() -> u64 eff [Ffi[Ptrs]] {
    let mut o = Overlapped { internal: 0, internal_high: 0, offset: 0, offset_high: 0, event: 0 };
    let (ok, e) = Ptrs::lock(9, 2, 0, 4294967295, 4294967295, inout o);
    if ok == 0 {
        widen_u64(e)
    } else {
        o.event
    }
}

pub fn main() -> u64 eff [Ffi[Ptrs]] {
    wrapping_add(wrapping_add(structs(), options()), wrapping_add(slices(), locking()))
}
"#;

const MIN_FFI_POINTERS_EMITTED: u64 = 4;

#[test]
fn vesper_foreign_struct_and_option_pointers_match() {
    big_stack(|| {
        let (total, emitted) =
            foreign_bodies(FFI_POINTERS_VSYS, FFI_POINTERS_SOURCE, "ffi_pointers");
        eprintln!(
            "foreign pointers: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert_eq!(total.worlds, 2, "{}", total.summary());
        assert!(
            emitted >= MIN_FFI_POINTERS_EMITTED,
            "only {emitted} pointer bodies came from Vesper (expected >= {MIN_FFI_POINTERS_EMITTED})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Separates the entries of one `FFI_PACKAGES` row.
const FFI_ENTRY_SEPARATOR: char = ',';

/// The `tests/ffi` packages the body hook plans (#6912): each with its entry
/// (or comma-separated entries) and the fewest functions that must come
/// from Vesper over all its entries, at both optimizer settings. Every package builds with 0 CLIF and 0 object differences; the
/// floor rises as the hook covers more of the packages' foreign forms.
const FFI_PACKAGES: &[(&str, &str, u64)] = &[
    ("tests/ffi/floats", "main", MIN_FFI_FLOATS_EMITTED),
    ("tests/ffi/callbacks", "main", MIN_FFI_CALLBACKS_EMITTED),
    ("tests/ffi/threads", "main", MIN_FFI_THREADS_EMITTED),
    (
        "tests/ffi/vsys_values",
        "main",
        MIN_FFI_VALUES_PACKAGE_EMITTED,
    ),
    ("tests/ffi/bridge", "main", MIN_FFI_BRIDGE_EMITTED),
    ("tests/ffi/foreign_memory", "main", MIN_FFI_MEMORY_EMITTED),
    ("tests/ffi/foreign_atomics", "main", MIN_FFI_ATOMICS_EMITTED),
    (
        "tests/ffi/handles",
        FFI_HANDLES_ENTRIES,
        MIN_FFI_HANDLES_EMITTED,
    ),
];

/// Every function of `foreign_atomics`: the sequence atomics, the mapping
/// and the pinned buffer.
const MIN_FFI_ATOMICS_EMITTED: u64 = 18;
/// The public functions of `handles` (a library with no `main`), comma
/// separated: each is built as its own entry.
const FFI_HANDLES_ENTRIES: &str =
    "roundtrip,tampered,paths,churn,seal_many,seal_many_stateless,empty";
/// The functions the entries of `handles` reach, added up: 34 at the two
/// optimizer settings together.
const MIN_FFI_HANDLES_EMITTED: u64 = 34;

/// Every function of `floats`: its callback and pointer cases hand C a
/// trampoline (#7069) or a plain pointer.
const MIN_FFI_FLOATS_EMITTED: u64 = 20;
/// Every function of `callbacks`: host callbacks, the loader's function
/// handles and signal handlers, at both optimizer settings.
const MIN_FFI_CALLBACKS_EMITTED: u64 = 16;
/// `threads` without `spawn`, whose `pthread_create` also takes an
/// `Option[u64]` out pointer.
const MIN_FFI_THREADS_EMITTED: u64 = 8;
/// Every function of `vsys_values` but one.
const MIN_FFI_VALUES_PACKAGE_EMITTED: u64 = 22;
/// `bridge` without its `parallel_for` cases (the callbacks lane's).
const MIN_FFI_BRIDGE_EMITTED: u64 = 22;
/// Every function of `foreign_memory`: consumed mappings, mapping results
/// and pinned buffers.
const MIN_FFI_MEMORY_EMITTED: u64 = 32;

#[test]
fn vesper_ffi_test_packages_match() {
    big_stack(|| {
        for &(dir, entry, floor) in FFI_PACKAGES {
            vesper();
            let checked = foreign_package(&check_harness::repo(), dir);
            let mut emitted = 0;
            for entry in entry.split(FFI_ENTRY_SEPARATOR) {
                let (total, entry_emitted) = checked_bodies(&checked, entry, dir);
                eprintln!(
                    "{dir} {entry}: {}; {entry_emitted} emitted",
                    total.summary()
                );
                assert!(total.is_clean(), "{dir} {entry}: {}", total.summary());
                emitted += entry_emitted;
            }
            assert!(
                emitted >= floor,
                "{dir}: only {emitted} bodies came from Vesper (expected >= {floor})"
            );
        }
    });
}

#[test]
fn vesper_chrono_and_loom_cas_port_bodies_match() {
    big_stack(|| {
        let cases = [
            ("crates/vesper-chrono/vesper-perf/x86_64", "perf_aux_commit"),
            ("crates/vesper-chrono/vesper", "x86_decode"),
        ];
        for (dir, entry) in cases {
            vesper();
            let checked = foreign_package(&check_harness::repo(), dir);
            let before_declined = CALL_DECLINED_HERE.with(std::cell::Cell::get);
            let (total, entry_emitted) = checked_bodies(&checked, entry, dir);
            let declined = CALL_DECLINED_HERE.with(std::cell::Cell::get) - before_declined;
            eprintln!(
                "{dir} {entry}: {}; {entry_emitted} emitted, {declined} call-declined",
                total.summary()
            );
            assert!(total.is_clean(), "{dir} {entry}: {}", total.summary());
            assert_eq!(
                declined, 0,
                "{dir} {entry}: {declined} call-declined (DECLINE_NO_CALLEE)"
            );
            assert!(entry_emitted > 0, "{dir} {entry}: 0 emitted");
        }
    });
}

/// `tests/ffi/foreign_alias`'s cases (#6912): each is built as the
/// package's `src/main.ves`, over the package's own `Loom.toml` and `.vsys`.
const FFI_ALIAS_CASES: &[&str] = &[
    "overlap_mappings",
    "overlap_mapping_and_pinned",
    "misaligned_mapping",
    "reuse_after_release",
    "adjacent_to_pinned",
];

/// The functions the five cases build from Vesper, added up: 2, 4, 2, 4
/// and 4 at the two optimizer settings together.
const MIN_FFI_ALIAS_EMITTED: u64 = 16;

#[test]
fn vesper_ffi_alias_cases_match() {
    big_stack(|| {
        let repo = check_harness::repo();
        let package = repo.join("tests/ffi/foreign_alias");
        let mut emitted = 0;
        for case in FFI_ALIAS_CASES {
            let copy = std::env::temp_dir()
                .join(format!("vesper-ffi-alias-{}-{case}", std::process::id()));
            let _ = std::fs::remove_dir_all(&copy);
            std::fs::create_dir_all(copy.join("src")).expect("make the package copy");
            std::fs::create_dir_all(copy.join("sys")).expect("make the package copy");
            std::fs::copy(package.join("Loom.toml"), copy.join("Loom.toml"))
                .expect("copy Loom.toml");
            std::fs::copy(package.join("sys/alias.vsys"), copy.join("sys/alias.vsys"))
                .expect("copy the .vsys");
            std::fs::copy(
                package.join(format!("cases/{case}.ves")),
                copy.join("src/main.ves"),
            )
            .expect("copy the case");
            vesper();
            let dir = copy.to_str().expect("a UTF-8 temp path");
            let checked = foreign_package(&repo, dir);
            let (total, case_emitted) = checked_bodies(&checked, "main", case);
            let _ = std::fs::remove_dir_all(&copy);
            eprintln!("{case}: {}; {case_emitted} emitted", total.summary());
            assert!(total.is_clean(), "{case}: {}", total.summary());
            emitted += case_emitted;
        }
        assert!(
            emitted >= MIN_FFI_ALIAS_EMITTED,
            "only {emitted} alias case bodies came from Vesper (expected >= {MIN_FFI_ALIAS_EMITTED})"
        );
    });
}

/// A library the sequence atomics fixture names and never calls: `foreign_bodies`
/// takes one to check the source against.
const SEQ_ATOMICS_VSYS: &str = r#"sys library Idle (
    target = "@TARGET@", abi = "@ABI@",
    link = "static", name = "idle", artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000"
) {
    fn idle_ping() -> ForeignVal[u32];
}
"#;

/// Atomic loads and stores of slices and sequences (`SeqOp::AtomicLoad` and
/// `AtomicStore`, #6912): fixed-width accesses of bytes (in bounds, past the
/// end, misaligned) and element-typed accesses of every one-word width and
/// both signs.
const SEQ_ATOMICS_SOURCE: &str = "
fn bytes() -> u64 {
    let mut b: ChunkSeq[u8] = ChunkSeq::with_capacity[u8](16);
    b.resize(16, 0);
    let stored = b.try_atomic_store_u32(4, 7, MemoryOrder::Release);
    let wide = b.try_atomic_store_u64(8, 99, MemoryOrder::SeqCst);
    let torn = b.try_atomic_store_u32(2, 1, MemoryOrder::Release);
    let past = b.try_atomic_store_u64(12, 1, MemoryOrder::Release);
    let low = match b.try_atomic_load_u32(4, MemoryOrder::Acquire) {
        Some(v) => widen_u64(v),
        None => 1000,
    };
    let high = match b.as_slice().try_atomic_load_u64(8, MemoryOrder::SeqCst) {
        Some(v) => v,
        None => 2000,
    };
    let lost = match b.try_atomic_load_u32(14, MemoryOrder::Relaxed) {
        Some(v) => widen_u64(v),
        None => 3000,
    };
    let mut r = wrapping_add(wrapping_add(low, high), lost);
    if stored && wide && !torn && !past {
        r = wrapping_add(r, 1);
    }
    r
}
fn unsigned_elements() -> u64 {
    let mut a: ChunkSeq[u8] = ChunkSeq::with_capacity[u8](4);
    a.resize(4, 0);
    let mut b: ChunkSeq[u32] = ChunkSeq::with_capacity[u32](4);
    b.resize(4, 0);
    let mut c: ChunkSeq[u64] = ChunkSeq::with_capacity[u64](4);
    c.resize(4, 0);
    let one = a.try_atomic_store(3, 250, MemoryOrder::SeqCst);
    let four = b.try_atomic_store(1, 4000000000, MemoryOrder::SeqCst);
    let eight = c.try_atomic_store(2, 18000000000000000000, MemoryOrder::Release);
    let past = a.try_atomic_store(4, 1, MemoryOrder::Release);
    let x = match a.as_slice().try_atomic_load(3, MemoryOrder::Acquire) {
        Some(v) => widen_u64(v),
        None => 1,
    };
    let y = match b.try_atomic_load(1, MemoryOrder::Acquire) {
        Some(v) => widen_u64(v),
        None => 2,
    };
    let z = match c.try_atomic_load(2, MemoryOrder::Relaxed) {
        Some(v) => v,
        None => 3,
    };
    let none = match b.as_slice().try_atomic_load(4, MemoryOrder::Relaxed) {
        Some(v) => widen_u64(v),
        None => 5,
    };
    let mut r = wrapping_add(wrapping_add(x, y), wrapping_add(z, none));
    if one && four && eight && !past {
        r = wrapping_add(r, 1);
    }
    r
}
fn signed_elements() -> i64 {
    let mut a: ChunkSeq[i8] = ChunkSeq::with_capacity[i8](4);
    a.resize(4, 0);
    let mut b: ChunkSeq[i16] = ChunkSeq::with_capacity[i16](4);
    b.resize(4, 0);
    let mut c: ChunkSeq[i32] = ChunkSeq::with_capacity[i32](4);
    c.resize(4, 0);
    let mut d: ChunkSeq[i64] = ChunkSeq::with_capacity[i64](4);
    d.resize(4, 0);
    let one = a.try_atomic_store(1, -5, MemoryOrder::SeqCst);
    let two = b.try_atomic_store(2, -300, MemoryOrder::SeqCst);
    let four = c.try_atomic_store(3, -70000, MemoryOrder::Release);
    let eight = d.try_atomic_store(0, -5000000000, MemoryOrder::Release);
    let w = match a.try_atomic_load(1, MemoryOrder::Acquire) {
        Some(v) => widen_i64(v),
        None => 1,
    };
    let x = match b.as_slice().try_atomic_load(2, MemoryOrder::Acquire) {
        Some(v) => widen_i64(v),
        None => 2,
    };
    let y = match c.try_atomic_load(3, MemoryOrder::SeqCst) {
        Some(v) => widen_i64(v),
        None => 3,
    };
    let z = match d.try_atomic_load(0, MemoryOrder::SeqCst) {
        Some(v) => v,
        None => 4,
    };
    let mut r = wrapping_add(wrapping_add(w, x), wrapping_add(y, z));
    if one && two && four && eight {
        r = wrapping_add(r, 1);
    }
    r
}
fn main() -> u64 {
    let s = signed_elements();
    wrapping_add(wrapping_add(bytes(), unsigned_elements()), wrapping_u64(s))
}
";

/// `bytes`, `unsigned_elements`, `signed_elements` and `main`, at the two
/// optimizer settings.
const MIN_SEQ_ATOMICS_EMITTED: u64 = 8;

#[test]
fn vesper_sequence_atomics_match() {
    big_stack(|| {
        let (total, emitted) = foreign_bodies(SEQ_ATOMICS_VSYS, SEQ_ATOMICS_SOURCE, "seq_atomics");
        eprintln!(
            "sequence atomics: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert!(total.is_clean(), "{}", total.summary());
        assert!(
            emitted >= MIN_SEQ_ATOMICS_EMITTED,
            "only {emitted} sequence atomics bodies came from Vesper (expected >= {MIN_SEQ_ATOMICS_EMITTED})"
        );
    });
}

/// Pinned buffers (#5959): imports taking a `Pinned[u8]` pass its
/// sequence's `(data, len)`.
const PINNED_VSYS: &str = r#"sys library Pin (
    target = "@TARGET@", abi = "@ABI@",
    link = "static", name = "pin", artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000"
) {
    fn pin_syscall(nr: i64, cmd: i64, inout attr: Pinned[u8]) -> ForeignVal[i64] errno;
    fn pin_read(in buf: Pinned[u8], n: u64) -> ForeignVal[u64];
    fn pin_keep(inout buf: Pinned[u8]) -> ForeignVal[u32];
}
"#;

/// The functions of `PINNED_SOURCE` that come from Vesper: `bpf`, `keep`,
/// `address_and_read` and `main`, with the runtime's own functions.
const MIN_PINNED_BODIES: u64 = 4;

const PINNED_SOURCE: &str = "
fn bpf(cmd: i64, sink a: ChunkSeq[u8]) -> i64 eff [Ffi[Pin]] {
    let mut pinned = Pinned { data: a };
    let (r, errno) = Pin::pin_syscall(321, cmd, inout pinned);
    let Pinned { data: _attr } = pinned;
    if r < 0 {
        wrapping_sub(0, widen_i64(errno))
    } else {
        r
    }
}
fn keep(sink a: ChunkSeq[u8]) -> u32 eff [Ffi[Pin]] {
    let mut pinned = Pinned { data: a };
    let n = Pin::pin_keep(inout pinned);
    let Pinned { data: _kept } = pinned;
    n
}
fn address_and_read(sink a: ChunkSeq[u8]) -> u64 eff [Ffi[Pin]] {
    let pinned = Pinned { data: a };
    let at = pinned.address();
    let n = Pin::pin_read(in pinned, 4);
    let Pinned { data: _d } = pinned;
    wrapping_add(at, n)
}
fn main() -> u64 eff [Ffi[Pin]] {
    let mut a: ChunkSeq[u8] = ChunkSeq::with_capacity[u8](16);
    a.resize(16, 0);
    let r = bpf(5, sink a);
    let mut b: ChunkSeq[u8] = ChunkSeq::with_capacity[u8](16);
    b.resize(16, 0);
    let k = keep(sink b);
    let mut c: ChunkSeq[u8] = ChunkSeq::with_capacity[u8](16);
    c.resize(16, 0);
    wrapping_add(wrapping_add(wrapping_u64(r), widen_u64(k)), address_and_read(sink c))
}
";

/// The `stage2_executable` fixture `vsys_pinned` (#5959): its `main` builds,
/// lends, reads and releases a `Pinned[u8]` through `match`es over the
/// foreign results, and the exe builder takes every definition from Vesper.
#[test]
fn vesper_plans_the_pinned_executable_fixture() {
    big_stack(|| {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vesper-port-harness/tests/stage2_executable/vsys_pinned");
        let vsys = std::fs::read_to_string(fixture.join("pinned.vsys")).expect("read the .vsys");
        let source = std::fs::read_to_string(fixture.join("src/main.ves")).expect("read main");
        let (total, emitted) = foreign_bodies(&vsys, &source, "pinned-fixture");
        assert!(total.is_clean(), "{}", total.summary());
        assert!(
            emitted >= PINNED_FIXTURE_BODIES,
            "only {emitted} fixture bodies came from Vesper (expected >= {PINNED_FIXTURE_BODIES})"
        );
    });
}

/// `main` of the `vsys_pinned` fixture, once on each optimizer path.
const PINNED_FIXTURE_BODIES: u64 = 2;

#[test]
fn vesper_bodies_taking_pinned_buffers_match() {
    big_stack(|| {
        let (total, emitted) = foreign_bodies(PINNED_VSYS, PINNED_SOURCE, "pinned");
        eprintln!(
            "pinned bodies: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert_eq!(total.worlds, 2, "{}", total.summary());
        assert!(
            emitted >= MIN_PINNED_BODIES,
            "only {emitted} pinned bodies came from Vesper (expected >= {MIN_PINNED_BODIES})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// The port pilot's callback-handle library (`fnptrs.ves`, #1502): its
/// `.vsys` block and its functions, with an entry that calls each.
#[test]
fn vesper_bodies_of_the_fnptrs_port_match() {
    big_stack(|| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vesper-port-pilot/vesper/fnptrs.ves");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let vsys: String = text
            .lines()
            .filter_map(|l| l.strip_prefix("// | "))
            .map(|l| format!("{l}\n"))
            .collect();
        let source = format!("{text}{FNPTRS_MAIN}");
        let (total, emitted) = foreign_bodies(&vsys, &source, "fnptrs");
        eprintln!(
            "fnptrs bodies: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert_eq!(total.worlds, 2, "{}", total.summary());
        assert!(
            emitted >= MIN_FNPTRS_BODIES,
            "only {emitted} fnptrs bodies came from Vesper (expected >= {MIN_FNPTRS_BODIES})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// One C symbol imported by operations of different forms with one C
/// signature (#2909): @vesper-std/env's `dlsym` of a `u64` and of an
/// `Option` of a callback, both `(i64, ptr) -> ptr` on a 64-bit target.
/// Each is a direct call of the one declaration, so all come from Vesper.
/// `probe_narrow` imports the symbol with another signature (an `i32`
/// result), which the walk calls through the first one's address: its
/// callers stay on the walk. `read_word` and `write_word` are `memcpy`
/// with the runtime's word signature, each lending a `u64` through a
/// pointer.
const SHARED_SYMBOL_VSYS: &str = r#"sys library Shared (
    target = "@TARGET@", abi = "@ABI@",
    link = "static", name = "shared", artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000"
) {
    callback Step(a: u64) -> ForeignVal[u64];
    fn shared_find(handle: u64, nocapture in name: CStr) -> ForeignVal[u64];
    #[link_name = "shared_find"]
    fn shared_find_step(handle: u64, nocapture in name: CStr) -> ForeignVal[Option[Step]];
    fn shared_other(x: u64) -> ForeignVal[u64];
    #[link_name = "shared_other"]
    fn shared_narrow(x: u64) -> ForeignVal[i32];
    #[link_name = "memcpy"]
    fn read_word(nocapture inout word: u64, address: u64, size: u64) -> ForeignVal[u64];
    #[link_name = "memcpy"]
    fn write_word(address: u64, nocapture inout word: u64, size: u64) -> ForeignVal[u64];
}
"#;

const SHARED_SYMBOL_SOURCE: &str = "
fn address(in name: Str) -> u64 eff [Ffi[Shared]] {
    match Shared::shared_find(0, in name.as_bytes()) {
        Result::Ok(a) => a,
        Result::Err(_) => 0,
    }
}
fn step(in name: Str) -> Option[Step] eff [Ffi[Shared]] {
    match Shared::shared_find_step(0, in name.as_bytes()) {
        Result::Ok(f) => f,
        Result::Err(_) => Option::None,
    }
}
fn other(x: u64) -> u64 eff [Ffi[Shared]] {
    Shared::shared_other(x)
}
fn narrow(x: u64) -> i32 eff [Ffi[Shared]] {
    Shared::shared_narrow(x)
}
fn word(address: u64, size: u64) -> u64 eff [Ffi[Shared]] {
    if address == 0 {
        return 0;
    }
    let mut w: u64 = 0;
    let _ = Shared::read_word(inout w, address, size);
    w
}
fn put(address: u64, v: u64) -> u64 eff [Ffi[Shared]] {
    let mut w = v;
    let _ = Shared::write_word(address, inout w, 8);
    w
}
fn main() -> u64 eff [Ffi[Shared]] {
    let mut n = address(in \"a\");
    n = wrapping_add(n, word(n, 8));
    n = wrapping_add(n, put(n, 3));
    match step(in \"b\") {
        Option::Some(_) => n = wrapping_add(n, 1),
        Option::None => {},
    }
    let _k = narrow(n);
    wrapping_add(n, other(n))
}
";

/// `address` and `step` (one signature for `shared_find`) and `word` and
/// `put` (`memcpy`, which the runtime also imports, with a `u64` lent
/// through a pointer) at both optimizer settings.
const MIN_SHARED_SYMBOL_BODIES: u64 = 8;

#[test]
fn vesper_bodies_sharing_a_symbol_match() {
    big_stack(|| {
        let (total, emitted) =
            foreign_bodies(SHARED_SYMBOL_VSYS, SHARED_SYMBOL_SOURCE, "shared_symbol");
        eprintln!(
            "shared symbol bodies: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert_eq!(total.worlds, 2, "{}", total.summary());
        assert!(
            emitted >= MIN_SHARED_SYMBOL_BODIES,
            "only {emitted} shared-symbol bodies came from Vesper (expected >= {MIN_SHARED_SYMBOL_BODIES})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// An entry for `fnptrs.ves` that reaches each of its functions.
const FNPTRS_MAIN: &str = "
fn main() -> u64 eff [Ffi[Ops]] {
    let mut n: u64 = 0;
    match open(3) {
        Option::Some(t) => {
            let mut u = t;
            swap(inout u);
            n = combine(in u, 1, 2);
            n = wrapping_add(n, call(pick(u, true), 4, 5));
        },
        Option::None => {},
    }
    match missing() {
        Option::Some(f) => n = wrapping_add(n, call(f, 6, 7)),
        Option::None => {},
    }
    match double() {
        Option::Some(f) => n = wrapping_add(n, call_unary(f, 8)),
        Option::None => {},
    }
    n
}
";

/// `fnptrs.ves`'s `find` (a C string argument and an `Option` of a
/// callback result), `double`, `call`, `call_unary` (calls through C
/// function pointers), `combine` (handle and word fields of an `in`
/// struct as arguments), `pick` (a struct field chosen by an `if`) and
/// `swap` (struct fields of an `inout` struct assigned, #2811), at both
/// optimizer settings. `open` and `missing` call `find` with a `Str` (not
/// a plain call of the walk): those stay on the walk.
const MIN_FNPTRS_BODIES: u64 = 14;

/// `FFI_SOURCE`'s `sum`, `word`, `small`, `signed`, `unit` (foreign calls of
/// scalars, narrow results and `bool`s), `use_ctx`, `peek` and `close`
/// (handles lent `inout`, `in` and `sink`), `twice` (calls of an `Ffi`
/// function), `blen`, `blen_text`, `words` and `fill` (slices) and
/// `opened` (a nullable handle result), `stepped` (a call through a C
/// function pointer) and `named` and `find_step` (C string arguments, a
/// refusable call's `Result`) and `status`, `moved` and `opens` (`errno`
/// imports' `(value, code)` pairs, one refusable) and `varied` and
/// `controlled` (variadic calls) and `new_words`, `stat_of` and `looked`
/// (a struct in its C layout lent `inout` and `in` to a pointer) and
/// `put_once` (a sub-slice lent to C after the bounds check's branch, every
/// argument read again before the call), at both optimizer settings.
const MIN_FOREIGN_BODIES: u64 = 60;

// #2654 slice 3: the `Option` results of `try_byte_at` and a slice's
// `try_get`, kept as words or built in memory (`seq_option`).
const SCALARS_6Y: &str = "
fn first(in s: Str) -> Option[u8] {
    s.try_byte_at(0)
}
fn byte_or(in s: Str, i: u64, d: u64) -> u64 {
    let o = s.try_byte_at(i);
    match o {
        Option::Some(b) => widen_u64(b),
        Option::None => d,
    }
}
fn pick(in xs: Slice[u64], i: u64) -> Option[u64] {
    xs.try_get(i)
}
fn small_or(in xs: Slice[u16], i: u64) -> u64 {
    let o = xs.try_get(i);
    match o {
        Option::Some(v) => widen_u64(v),
        Option::None => 99,
    }
}
fn unwrap_or(o: Option[u64], d: u64) -> u64 {
    match o {
        Option::Some(v) => v,
        Option::None => d,
    }
}
fn main() -> i64 {
    let s: String = \"hello\";
    let mut w: ChunkSeq[u64] = ChunkSeq::new[u64]();
    w.push(7);
    w.push(11);
    let mut h: ChunkSeq[u16] = ChunkSeq::new[u16]();
    h.push(300);
    let a = match first(in s.as_str()) {
        Option::Some(b) => widen_u64(b),
        Option::None => 0,
    };
    let b = byte_or(in s.as_str(), 4, 1) ^ byte_or(in s.as_str(), 9, 2);
    let c = unwrap_or(pick(in w.as_slice(), 1), 3) ^ unwrap_or(pick(in w.as_slice(), 5), 4);
    let d = small_or(in h.as_slice(), 0) ^ small_or(in h.as_slice(), 1);
    wrapping_i64(a ^ b ^ c ^ d)
}
";

#[test]
fn vesper_scalar_bodies_try_byte_at_and_try_get_options() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_6Y);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the #2654 slice 3 program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("scalars_6y", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "scalars_6y: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 4 } else { 8 };
        assert!(
            emitted >= min_emitted,
            "#2654 slice 3 functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// ChunkSeq values (#2750): a sequence is its header's handle word, read
/// through `len`, a checked element and `as_slice`, kept in a register or
/// a home slot as the walk keeps it, passed `in` and `inout`.
const CHUNK_SEQS: &str = "
fn count(in s: ChunkSeq[u64]) -> u64 {
    s.len()
}
fn count_plus(in s: ChunkSeq[u8], k: u64) -> u64 {
    wrapping_add(s.len(), k)
}
fn word_at(in s: ChunkSeq[u64], i: u64) -> u64 eff [Fail[RuntimeError]] {
    s[i]
}
fn small_at(in s: ChunkSeq[u8], in t: ChunkSeq[u32], i: u64) -> u64 eff [Fail[RuntimeError]] {
    wrapping_add(widen_u64(s[i]), widen_u64(t[i]))
}
fn half_at(in s: ChunkSeq[u16], in z: ChunkSeq[i32], i: u64) -> i64 eff [Fail[RuntimeError]] {
    wrapping_add(widen_i64(s[i]), widen_i64(z[i]))
}
fn float_at(in s: ChunkSeq[f64], i: u64) -> f64 eff [Fail[RuntimeError]] {
    s[i] * 2.0
}
fn slice_len(in xs: Slice[u64]) -> u64 {
    wrapping_mul(xs.len(), 3)
}
fn via_slice(in s: ChunkSeq[u64]) -> u64 {
    slice_len(in s.as_slice())
}
fn inout_len(inout s: ChunkSeq[u64]) -> u64 {
    s.len()
}
fn relay_len(in s: ChunkSeq[u64]) -> u64 {
    wrapping_add(count(in s), 1)
}
fn pass_on(n: u64) -> ChunkSeq[u64] {
    let t: ChunkSeq[u64] = made(n);
    t
}
fn grow(inout s: ChunkSeq[u64], x: u64) {
    s.push(x);
}
fn grow_twice(inout s: ChunkSeq[u32], x: u32) -> u64 {
    s.push(x);
    s.push(x);
    s.len()
}
fn resize_to(inout s: ChunkSeq[u64], n: u64) {
    if s.len() < n {
        s.resize(n, 0);
    }
}
fn shrink_to(inout s: ChunkSeq[u8], n: u64) -> u64 {
    s.resize(n, 7);
    s.len()
}
fn append(inout s: ChunkSeq[u64], in xs: Slice[u64]) {
    s.extend(in xs);
}
fn append_seq(inout s: ChunkSeq[u16], in t: ChunkSeq[u16]) -> u64 {
    s.extend(in t.as_slice());
    s.len()
}
fn reserve_more(inout s: ChunkSeq[u64], n: u64) -> u64 {
    s.reserve(n);
    s.len()
}
fn reserve_bytes(inout s: ChunkSeq[u8], n: u64) {
    s.reserve(wrapping_add(wrapping_mul(n, 8), 1024));
    s.push(1);
}
fn set_at(inout s: ChunkSeq[u64], i: u64, x: u64) -> bool {
    s.try_set(i, x)
}
fn put_at(inout s: ChunkSeq[u64], i: u64, x: u64) eff [Fail[RuntimeError]] {
    s.set(i, x);
}
fn fresh() -> ChunkSeq[u64] {
    ChunkSeq::new[u64]()
}
fn fresh_bytes() -> ChunkSeq[u8] {
    ChunkSeq::new[u8]()
}
fn made(n: u64) -> ChunkSeq[u64] {
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(n);
    s
}
fn main() -> i64 {
    let mut w: ChunkSeq[u64] = ChunkSeq::new[u64]();
    w.push(7);
    w.push(11);
    let mut b: ChunkSeq[u8] = ChunkSeq::new[u8]();
    b.push(200);
    b.push(3);
    let mut q: ChunkSeq[u32] = ChunkSeq::new[u32]();
    q.push(70000);
    q.push(5);
    let mut h: ChunkSeq[u16] = ChunkSeq::new[u16]();
    h.push(300);
    h.push(40000);
    let mut z: ChunkSeq[i32] = ChunkSeq::new[i32]();
    z.push(-3);
    z.push(9);
    let mut f: ChunkSeq[f64] = ChunkSeq::new[f64]();
    f.push(1.5);
    f.push(-2.25);
    grow(inout w, 13);
    let g = grow_twice(inout q, 6);
    resize_to(inout w, 6);
    let mut sb: ChunkSeq[u8] = ChunkSeq::new[u8]();
    let sl = shrink_to(inout sb, 5) ^ shrink_to(inout sb, 2) ^ shrink_to(inout sb, 9);
    let mut ws: ChunkSeq[u64] = ChunkSeq::new[u64]();
    append(inout ws, in w.as_slice());
    append(inout ws, in w.as_slice());
    let mut hs: ChunkSeq[u16] = ChunkSeq::new[u16]();
    let hl = append_seq(inout hs, in h) ^ append_seq(inout hs, in h) ^ ws.len() ^ sl;
    let ok = set_at(inout w, 4, 99);
    let lens = count(in w) ^ count_plus(in b, 5) ^ via_slice(in w) ^ inout_len(inout w)
        ^ relay_len(in w) ^ g ^ hl ^ (if ok { 1 } else { 0 });
    let m = pass_on(41);
    let mut e = fresh();
    grow(inout e, 3);
    let mut eb = fresh_bytes();
    eb.push(9);
    handle Fail[RuntimeError] in {
        put_at(inout w, 5, 17);
        let a = word_at(in w, 1) ^ small_at(in b, in q, 0) ^ word_at(in m, 0) ^ word_at(in e, 0) ^ count_plus(in eb, 1);
        let c = half_at(in h, in z, 1);
        let d = saturating_i64(float_at(in f, 1));
        let e = word_at(in w, 9);
        wrapping_i64(a ^ lens ^ word_at(in w, 5)) ^ c ^ d ^ wrapping_i64(e)
    } with {
        return value => value,
        raise(error, resume) => 4242,
    }
}
";

#[test]
fn vesper_chunk_seq_bodies_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(CHUNK_SEQS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("chunk_seqs", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "chunk_seqs: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_CHUNK_SEQ_EMITTED / 2
        } else {
            MIN_CHUNK_SEQ_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} ChunkSeq functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `CHUNK_SEQS`'s functions emitted from Vesper, both settings, both
/// comparisons of a JIT-running host.
const MIN_CHUNK_SEQ_EMITTED: u64 = 72;

/// Enum values whose payload is a sequence handle (`Option[ChunkSeq[u64]]`,
/// as `find_last_reads` of the native backend returns): built, matched,
/// moved out of an arm, and returned early on `None`.
const OPTION_SEQS: &str = "
fn maybe(n: u64) -> Option[ChunkSeq[u64]] {
    if n == 0 {
        return Option::None;
    }
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(n);
    s.push(wrapping_add(n, 1));
    Option::Some(s)
}
fn sum_of(n: u64) -> u64 {
    let s = match maybe(n) {
        Option::Some(s) => s,
        Option::None => return 99,
    };
    let first = match s.try_get(0) {
        Option::Some(x) => x,
        Option::None => 0,
    };
    wrapping_add(first, s.len())
}
fn len_or(n: u64) -> u64 {
    match maybe(n) {
        Option::Some(s) => s.len(),
        Option::None => 0,
    }
}
fn main() -> i64 {
    wrapping_i64(wrapping_add(wrapping_add(sum_of(0), sum_of(5)), len_or(3)))
}
";

#[test]
fn vesper_option_seq_bodies_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(OPTION_SEQS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("option_seqs", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "option_seqs: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert!(
            emitted >= MIN_OPTION_SEQ_EMITTED,
            "only {emitted} Option[ChunkSeq] functions came from Vesper (expected {MIN_OPTION_SEQ_EMITTED})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `OPTION_SEQS`'s functions emitted from Vesper.
const MIN_OPTION_SEQ_EMITTED: u64 = 9;

/// Sequence drop slots (#2653): `ChunkSeq` locals bound from calls or from
/// an `if` or `match` that joins several (a block parameter, #2909), freed
/// when bound again, at each return and at each failure that leaves the
/// function (#2909), left empty when moved out; and
/// temporary sequences, freed after the call that borrows them or where
/// they are discarded.
const SEQ_DROPS: &str = "
fn fresh(n: u64) -> ChunkSeq[u64] {
    // Recursive, so the optimizer keeps the calls to it.
    if n > 1000 {
        return fresh(wrapping_sub(n, 1000));
    }
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(n);
    s.push(wrapping_add(n, 1));
    s
}
fn sized(n: u64) -> u64 {
    let s = fresh(n);
    s.len()
}
fn first_of(n: u64) -> u64 eff [Fail[RuntimeError]] {
    let s = fresh(n);
    s[0]
}
fn longer(n: u64, k: u64) -> u64 {
    let a = fresh(n);
    let b = fresh(k);
    if n < k {
        wrapping_add(a.len(), b.len())
    } else {
        a.len()
    }
}
fn handed(n: u64) -> ChunkSeq[u64] {
    let s = fresh(n);
    let t = s;
    t
}
fn rebound(n: u64) -> u64 {
    let mut s = fresh(n);
    let first = s.len();
    s = fresh(wrapping_add(n, 2));
    wrapping_add(first, s.len())
}
fn unused(n: u64) -> u64 {
    let s: ChunkSeq[u8] = ChunkSeq::new[u8]();
    wrapping_mul(n, 3)
}
fn count_of(in s: ChunkSeq[u64]) -> u64 {
    s.len()
}
fn temp_len(n: u64) -> u64 {
    count_of(in fresh(n))
}
fn temp_pair(n: u64) -> u64 {
    wrapping_add(count_of(in fresh(n)), count_of(in fresh(wrapping_add(n, 1))))
}
fn discarded(n: u64) -> u64 {
    fresh(n);
    wrapping_add(n, 1)
}
fn chosen(n: u64) -> u64 {
    let s = if n > 3 { fresh(n) } else { ChunkSeq::new[u64]() };
    s.len()
}
fn matched(n: u64) -> u64 {
    let mut s = match n {
        0 => ChunkSeq::new[u64](),
        1 => fresh(1),
        _ => fresh(wrapping_add(n, 4)),
    };
    let first = s.len();
    s = if n > 2 { fresh(n) } else { fresh(wrapping_add(n, 9)) };
    wrapping_add(first, s.len())
}
fn too_long(n: u64) -> u64 eff [Fail[u64]] {
    let s = fresh(n);
    let t = fresh(wrapping_add(n, 3));
    if n > 5 {
        Fail::raise(s.len());
    }
    wrapping_add(s.len(), t.len())
}
fn relayed(n: u64) -> u64 eff [Fail[u64]] {
    let s = fresh(n);
    let k = too_long(n);
    wrapping_add(k, s.len())
}
fn picked(n: u64) -> u64 eff [Fail[RuntimeError]] {
    let s = fresh(n);
    let t = fresh(wrapping_add(n, 1));
    wrapping_add(s[n], t[0])
}
copy struct Pair {
    lo: u64,
    hi: u64,
}
fn ordered(n: u64, k: u64) -> Pair {
    let p = match n < k {
        true => Pair { lo: n, hi: k },
        false => return Pair { lo: k, hi: n },
    };
    p
}
fn spread(n: u64, k: u64) -> u64 {
    let p = ordered(n, k);
    wrapping_sub(p.hi, p.lo)
}
fn cells(n: u64) -> u64 {
    let mut slots = ChunkSeq::new[Atomic[u64]]();
    let mut marks = ChunkSeq::new[Atomic[bool]]();
    for i in 0..n {
        let slot: Atomic[u64] = Atomic::new(i);
        slots.push(sink slot);
        let mark: Atomic[bool] = Atomic::new(false);
        marks.push(sink mark);
    }
    wrapping_add(slots.len(), marks.len())
}
struct Cells {
    slots: ChunkSeq[Atomic[u64]],
    mask: u64,
}
fn cells_new(n: u64) -> Cells {
    let mut slots = ChunkSeq::new[Atomic[u64]]();
    for i in 0..n {
        let slot: Atomic[u64] = Atomic::new(i);
        slots.push(sink slot);
    }
    Cells { slots: slots, mask: wrapping_sub(n, 1) }
}
fn cells_use(n: u64) -> u64 {
    let c = cells_new(n);
    cells_len(in c)
}
fn cells_len(in c: Cells) -> u64 {
    wrapping_add(c.slots.len(), c.mask)
}
fn main() -> i64 {
    let h = handed(4);
    let total = sized(3) ^ longer(1, 2) ^ longer(5, 2) ^ rebound(7) ^ unused(9) ^ h.len()
        ^ temp_len(2) ^ temp_pair(5) ^ discarded(6) ^ chosen(2) ^ chosen(8) ^ matched(0)
        ^ matched(1) ^ matched(6) ^ spread(3, 9) ^ spread(9, 3) ^ cells(3) ^ cells_use(4);
    let raised = handle Fail[u64] in {
        too_long(2) ^ too_long(9) ^ relayed(1) ^ relayed(7)
    } with {
        return value => value,
        raise(error, resume) => wrapping_mul(error, 100),
    };
    handle Fail[RuntimeError] in {
        wrapping_i64(total ^ raised ^ first_of(11) ^ picked(0) ^ picked(1) ^ picked(5))
    } with {
        return value => value,
        raise(error, resume) => 4242,
    }
}
";

#[test]
fn vesper_seq_drop_slots_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SEQ_DROPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("seq_drops", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "seq_drops: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_SEQ_DROPS_EMITTED / 2
        } else {
            MIN_SEQ_DROPS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} drop slot functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `SEQ_DROPS`'s functions emitted from Vesper on this test's thread, both
/// settings, both comparisons of a JIT-running host.
const MIN_SEQ_DROPS_EMITTED: u64 = 64;

/// Sequence drop slots and temporaries whose elements own memory: a
/// sequence of sequences, of strings and of structs, a struct local that
/// owns such a sequence, a call result of that type dropped as a temporary,
/// and a `let` bound from a borrowed `if let` (which is no slot).
const OWNING_ELEMENTS: &str = "
struct Bank {
    base: u64,
    regs: ChunkSeq[u64],
}
struct Fabric {
    files: ChunkSeq[Bank],
    names: ChunkSeq[String],
}
fn bank(n: u64) -> Bank {
    let mut regs: ChunkSeq[u64] = ChunkSeq::new[u64]();
    regs.push(n);
    Bank { base: n, regs: regs }
}
fn name(i: u64) -> String {
    let mut s = String::new();
    s.push_str(in \"file\");
    s.push_char(if i == 0 { 48 } else { 49 });
    s
}
fn fabric(n: u64) -> Fabric {
    if n > 1000 {
        return fabric(wrapping_sub(n, 1000));
    }
    let mut f = Fabric {
        files: ChunkSeq::with_capacity[Bank](n),
        names: ChunkSeq::with_capacity[String](n),
    };
    for i in 0..n {
        f.files.push(bank(i));
        f.names.push(name(i));
    }
    f
}
fn nested(n: u64) -> u64 {
    let mut rows: ChunkSeq[ChunkSeq[u64]] = ChunkSeq::new[ChunkSeq[u64]]();
    for i in 0..n {
        let mut row: ChunkSeq[u64] = ChunkSeq::new[u64]();
        row.push(i);
        rows.push(sink row);
    }
    rows.len()
}
fn names_of(n: u64) -> ChunkSeq[String] {
    if n > 1000 {
        return names_of(wrapping_sub(n, 1000));
    }
    let mut acc: ChunkSeq[String] = ChunkSeq::new[String]();
    for i in 0..n {
        acc.push(name(i));
    }
    acc
}
fn name_count(in v: ChunkSeq[String]) -> u64 {
    v.len()
}
fn temp_names(n: u64) -> u64 {
    name_count(in names_of(n))
}
fn banks(n: u64) -> u64 {
    let f = fabric(n);
    wrapping_add(f.files.len(), f.names.len())
}
struct Step {
    statements: ChunkSeq[u32],
    action: u64,
}
struct Flow {
    steps: ChunkSeq[Step],
}
fn close(inout flow: Flow, pc: u64, action: u64) {
    if let Option::Some(step) = flow.steps.try_get_mut(pc) {
        step.action = action;
    }
}
fn flow_new(n: u64) -> Flow {
    if n > 1000 {
        return flow_new(wrapping_sub(n, 1000));
    }
    let mut flow = Flow { steps: ChunkSeq::new[Step]() };
    for i in 0..n {
        flow.steps.push(Step { statements: ChunkSeq::new[u32](), action: i });
    }
    flow
}
fn closed(n: u64) -> u64 {
    let mut flow = flow_new(n);
    close(inout flow, 1, 7);
    flow.steps.len()
}
fn pop_bank(inout f: Fabric) -> Option[Bank] {
    f.files.pop()
}
fn popped(n: u64) -> u64 {
    let mut f = fabric(n);
    match pop_bank(inout f) {
        Option::Some(b) => b.base,
        Option::None => 0,
    }
}
struct Tree {
    children: ChunkSeq[Tree],
    tag: u64,
}
fn leaf(n: u64) -> u64 {
    let t = Tree { children: ChunkSeq::new[Tree](), tag: n };
    t.tag
}
fn main() -> i64 {
    wrapping_i64(nested(3) ^ temp_names(2) ^ banks(2) ^ closed(3) ^ leaf(5) ^ popped(3))
}
";

#[test]
fn vesper_owning_element_drops_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(OWNING_ELEMENTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("owning_element_drops", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "owning_element_drops: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Early returns from a body with sequence drop slots (#2909, the hybrid
/// codegen_control module's `build_vtable_data`): each `return` frees
/// every slot still holding a sequence (`exit_to`'s `seq_drop_exit`)
/// before it returns, and a slot moved out by the `return` is empty.
const EXIT_DROPS: &str = "
fn fresh(n: u64) -> ChunkSeq[u64] {
    // Recursive, so the optimizer keeps the calls to it.
    if n > 1000 {
        return fresh(wrapping_sub(n, 1000));
    }
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(n);
    s
}
fn early(n: u64) -> u64 {
    let s = fresh(n);
    if n > 5 {
        return s.len();
    }
    wrapping_add(s.len(), 1)
}
fn early_seq(n: u64) -> ChunkSeq[u64] {
    let s = fresh(n);
    let t = fresh(wrapping_add(n, 1));
    if n > 5 {
        return s;
    }
    t
}
fn early_none(n: u64) -> Option[u64] {
    let s = fresh(n);
    if n > 5 {
        return Option::None;
    }
    Option::Some(s.len())
}
fn main() -> i64 {
    let a = early_seq(7);
    let b = early_seq(2);
    let c = match early_none(3) {
        Option::Some(v) => v,
        Option::None => 9,
    };
    let d = match early_none(8) {
        Option::Some(v) => v,
        Option::None => 11,
    };
    wrapping_i64(early(2) ^ early(9) ^ a.len() ^ b.len() ^ c ^ d)
}
";

#[test]
fn vesper_exit_drops_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(EXIT_DROPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("exit_drops", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "exit_drops: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_EXIT_DROPS_EMITTED / 2
        } else {
            MIN_EXIT_DROPS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} early-return drop functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `EXIT_DROPS`' functions emitted from Vesper on this test's thread, both
/// settings, both comparisons of a JIT-running host.
const MIN_EXIT_DROPS_EMITTED: u64 = 14;

/// Writes of an owning field (#4928, the hybrid codegen_scalar module's
/// `room_new`): a struct slot, or an `inout` parameter, that takes a
/// sequence in a field frees the sequence it held first (`drop_replaced`),
/// unless the struct was moved out since it was last whole.
const FIELD_WRITE_DROPS: &str = "
struct Arena {
    n: u64,
    data: ChunkSeq[u64],
    spare: ChunkSeq[u64],
}
fn fresh(n: u64) -> ChunkSeq[u64] {
    // Recursive, so the optimizer keeps the calls to it.
    if n > 1000 {
        return fresh(wrapping_sub(n, 1000));
    }
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(n);
    s
}
fn make(n: u64) -> Arena {
    Arena { n: n, data: fresh(n), spare: fresh(wrapping_add(n, 1)) }
}
fn refill(inout a: Arena, n: u64) {
    let d = fresh(n);
    a.data = d;
    a.n = n;
}
fn local_write(n: u64) -> u64 {
    let mut a = make(n);
    let d = fresh(wrapping_add(n, 2));
    a.data = d;
    a.n = wrapping_add(a.n, 1);
    wrapping_add(a.n, a.data.len())
}
fn local_write_twice(n: u64) -> u64 {
    let mut a = make(n);
    let d = fresh(wrapping_add(n, 2));
    a.data = d;
    let e = fresh(wrapping_add(n, 3));
    a.spare = e;
    wrapping_add(a.data.len(), a.spare.len())
}
fn through_param(n: u64) -> u64 {
    let mut a = make(n);
    refill(inout a, wrapping_add(n, 4));
    wrapping_add(a.n, a.data.len())
}
fn branchy(n: u64) -> u64 {
    let mut a = make(n);
    if n > 5 {
        let d = fresh(n);
        a.data = d;
    }
    wrapping_add(a.n, a.data.len())
}
fn main() -> i64 {
    wrapping_i64(
        local_write(3) ^ local_write(9) ^ local_write_twice(2) ^ through_param(5)
            ^ branchy(1) ^ branchy(8)
    )
}
";

#[test]
fn vesper_field_write_drops_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FIELD_WRITE_DROPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("field_write_drops", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "field_write_drops: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_FIELD_WRITE_DROPS_EMITTED / 2
        } else {
            MIN_FIELD_WRITE_DROPS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} field write drop functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `FIELD_WRITE_DROPS`' functions emitted from Vesper on this test's
/// thread, both settings, both comparisons of a JIT-running host.
const MIN_FIELD_WRITE_DROPS_EMITTED: u64 = 24;

/// Exits and failures of a function with sequence drop slots that returns
/// a small enum's words (fmt `capture`, #4077): each `return` and each
/// `fail` frees every slot before the words go back (`exit_to`'s
/// `seq_drop_exit`, then `enum_words`; `fail_exit`'s drops).
const FAIL_EXIT_DROPS: &str = "
enum Sign {
    Neg,
    Zero,
    Pos(u8),
}
fn fresh(n: u64) -> ChunkSeq[u64] {
    // Recursive, so the optimizer keeps the calls to it.
    if n > 1000 {
        return fresh(wrapping_sub(n, 1000));
    }
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(n);
    s
}
fn quiet(n: u64) -> Option[u64] {
    let s = fresh(n);
    let t = fresh(wrapping_add(n, 1));
    if n > 5 {
        return Option::Some(wrapping_add(s.len(), t.len()));
    }
    if n == 0 {
        return Option::None;
    }
    Option::Some(s.len())
}
fn probe(n: u64) -> Option[u64] eff [Fail[u64]] {
    let s = fresh(n);
    if n > 50 {
        Fail::raise(n);
    }
    if n > 5 {
        return Option::Some(s.len());
    }
    let t = fresh(wrapping_add(n, 1));
    if n == 0 {
        return Option::None;
    }
    Option::Some(wrapping_add(s.len(), t.len()))
}
fn settle(n: u64) -> Sign eff [Fail[u64]] {
    let s = fresh(n);
    let t = fresh(wrapping_add(n, 2));
    if n > 90 {
        Fail::raise(wrapping_add(n, s.len()));
    }
    if n > 40 {
        return Sign::Neg;
    }
    if n > 20 {
        return Sign::Pos(wrapping_u8(wrapping_add(t.len(), s.len())));
    }
    Sign::Zero
}
fn score(n: u64) -> u64 {
    handle Fail[u64] in {
        let a = match probe(n) {
            Option::Some(v) => v,
            Option::None => 7,
        };
        let b = match settle(n) {
            Sign::Neg => 11,
            Sign::Zero => 12,
            Sign::Pos(x) => widen_u64(x),
        };
        let c = match quiet(n) {
            Option::Some(v) => v,
            Option::None => 13,
        };
        wrapping_add(wrapping_add(a, b), c)
    } with {
        return value => value,
        raise(error, resume) => wrapping_add(error, 1000),
    }
}
fn main() -> i64 {
    wrapping_i64(score(0) ^ score(3) ^ score(8) ^ score(25) ^ score(45) ^ score(60) ^ score(95))
}
";

#[test]
fn vesper_fail_exit_drops_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FAIL_EXIT_DROPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("fail_exit_drops", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "fail_exit_drops: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_FAIL_EXIT_DROPS_EMITTED / 2
        } else {
            MIN_FAIL_EXIT_DROPS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} fail-exit drop functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `FAIL_EXIT_DROPS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_FAIL_EXIT_DROPS_EMITTED: u64 = 18;

/// Failures that leave a function with sequence drop slots from inside a
/// handler's graph (#4077, bench `exact_paired_differences` inlines a
/// `div` that handles `RuntimeError`): a `Fail` of the function's own row
/// raised in the handled body or in the `raise` clause, and a `return`
/// from the body, free every slot (`seq_drop_exit(0)`); a failure the
/// handler takes frees nothing of the function's.
const HANDLED_FAIL_DROPS: &str = "
struct Esc {
    v: u64,
}
enum Small {
    Tiny(u8),
}
fn fresh(n: u64) -> ChunkSeq[u64] {
    // Recursive, so the optimizer keeps the calls to it.
    if n > 1000 {
        return fresh(wrapping_sub(n, 1000));
    }
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(n);
    s
}
fn escape(n: u64) eff [Fail[Esc]] {
    // A callee that raises, so the failure leaves the handled body through
    // a call.
    if n > 1000000 {
        escape(wrapping_sub(n, 1));
    }
    Fail::raise(Esc { v: n });
}
fn guarded(n: u64) -> u64 eff [Fail[Esc]] {
    let s = fresh(n);
    let t = fresh(wrapping_add(n, 1));
    let r = handle Fail[u8] in {
        if n > 80 {
            escape(n);
        }
        if n > 50 {
            Fail::raise(wrapping_u8(n));
        }
        wrapping_add(s.len(), t.len())
    } with {
        return v => v,
        raise(e, k) => {
            if n == 51 {
                Fail::raise(Esc { v: wrapping_add(n, 7) });
            }
            widen_u64(e)
        },
    };
    wrapping_add(r, s.len())
}
fn leaves(n: u64) -> u64 eff [Fail[Esc]] {
    let s = fresh(n);
    let r = handle Fail[u8] in {
        if n > 60 {
            return wrapping_add(s.len(), 100);
        }
        if n > 30 {
            Fail::raise(wrapping_u8(n));
        }
        s.len()
    } with {
        return v => v,
        raise(e, k) => widen_u64(e),
    };
    wrapping_add(r, 1)
}
fn score(n: u64) -> u64 {
    handle Fail[Esc] in {
        wrapping_add(guarded(n), leaves(n))
    } with {
        return value => value,
        raise(error, resume) => wrapping_add(error.v, 1000),
    }
}
fn main() -> i64 {
    wrapping_i64(score(3) ^ score(40) ^ score(51) ^ score(55) ^ score(70) ^ score(95))
}
";

#[test]
fn vesper_handled_fail_drops_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(HANDLED_FAIL_DROPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("handled_fail_drops", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "handled_fail_drops: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_HANDLED_FAIL_DROPS_EMITTED / 2
        } else {
            MIN_HANDLED_FAIL_DROPS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} handled fail drop functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `HANDLED_FAIL_DROPS`' functions emitted from Vesper on this test's
/// thread, both settings, both comparisons of a JIT-running host.
const MIN_HANDLED_FAIL_DROPS_EMITTED: u64 = 18;

/// `sink` sequence parameters as drop slots (#2909, the hybrid doc
/// module's `divergent`): the parameter's variable is the slot, freed at
/// each return unless a move out left it empty.
const SINK_SEQ_PARAMS: &str = "
fn fresh(n: u64) -> ChunkSeq[u64] {
    // Recursive, so the optimizer keeps the calls to it.
    if n > 1000 {
        return fresh(wrapping_sub(n, 1000));
    }
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(n);
    s
}
fn divergent(sink page: ChunkSeq[u64]) -> ChunkSeq[u64] {
    page
}
fn sunk_len(sink s: ChunkSeq[u64]) -> u64 {
    wrapping_add(s.len(), 1)
}
fn kept_or_fresh(sink s: ChunkSeq[u64], n: u64) -> ChunkSeq[u64] {
    if n > 3 {
        s
    } else {
        fresh(n)
    }
}
fn main() -> i64 {
    let a = divergent(fresh(2));
    let b = kept_or_fresh(fresh(3), 5);
    let c = kept_or_fresh(fresh(4), 1);
    wrapping_i64(a.len() ^ sunk_len(fresh(6)) ^ b.len() ^ c.len())
}
";

#[test]
fn vesper_sink_seq_params_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SINK_SEQ_PARAMS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("sink_seq_params", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "sink_seq_params: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_SINK_SEQ_EMITTED / 2
        } else {
            MIN_SINK_SEQ_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} sink sequence functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `SINK_SEQ_PARAMS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_SINK_SEQ_EMITTED: u64 = 12;

/// `in` string and slice views passed to plain calls (#2751): string
/// literals, `String` and `Str` parameters, `as_str`, `as_bytes` and
/// `as_slice` views, and a callee whose row is a capability effect only.
/// `of_local`'s `String` local is a drop slot (`SeqDrop::Str`), which
/// stays with the walk.
const VIEW_ARGS: &str = "
fn str_len(in s: Str) -> u64 {
    wrapping_add(s.len(), 1)
}
fn text_len(in s: String) -> u64 {
    wrapping_mul(s.len(), 3)
}
fn byte_count(in xs: Slice[u8]) -> u64 {
    wrapping_add(xs.len(), 5)
}
fn word_sum(in xs: Slice[u64], d: u64) -> u64 {
    wrapping_add(xs.len(), d)
}
fn timed(in s: Str, x: u64) -> u64 eff [ConstTime] {
    wrapping_mul(x, 5)
}
fn of_literal() -> u64 {
    str_len(in \"hello\")
}
fn of_param(in s: Str) -> u64 {
    wrapping_add(str_len(in s), byte_count(in s.as_bytes()))
}
fn of_text(in s: String) -> u64 {
    text_len(in s) ^ str_len(in s.as_str())
}
fn of_local(d: u64) -> u64 {
    let s: String = \"local text\";
    wrapping_add(text_len(in s), d)
}
fn of_slice(in xs: Slice[u64], d: u64) -> u64 {
    word_sum(in xs, d)
}
fn of_seq(in q: ChunkSeq[u64]) -> u64 {
    word_sum(in q.as_slice(), 2)
}
fn of_timed() -> u64 eff [ConstTime] {
    timed(in \"abc\", 3)
}
fn accumulate(inout acc: u64, x: u64) -> Unit eff [ConstTime] {
    acc = wrapping_add(acc, x);
}
fn digested(x: u64) -> u64 eff [ConstTime] {
    let mut acc: u64 = 7;
    accumulate(inout acc, x);
    acc
}
fn main() -> i64 {
    let mut q: ChunkSeq[u64] = ChunkSeq::new[u64]();
    q.push(7);
    q.push(11);
    let t: String = \"some text\";
    let a = of_literal() ^ of_param(in \"view\") ^ of_text(in t) ^ of_local(4);
    let b = of_slice(in q.as_slice(), 9) ^ of_seq(in q) ^ of_timed() ^ digested(5);
    wrapping_i64(a ^ wrapping_mul(b, 7))
}
";

#[test]
fn vesper_view_arguments_to_plain_calls_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(VIEW_ARGS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("view_args", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "view_args: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_VIEW_ARGS_EMITTED / 2
        } else {
            MIN_VIEW_ARGS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} view argument functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `VIEW_ARGS`' functions emitted from Vesper, both settings, both
/// comparisons of a JIT-running host.
const MIN_VIEW_ARGS_EMITTED: u64 = 52;

/// Generic function instances (#2715), lent with their types substituted:
/// type parameters at scalar arguments (`i64`, `u8`, `bool`, `f64`) and at
/// a plain generic struct, a generic calling a non-generic function, and
/// one calling itself at its own instance.
const GENERIC_SOURCE: &str = "
copy struct Pair[T: mod copy] {
    a: T,
    b: T,
}
fn id[T](sink x: T) -> T {
    x
}
fn pick[T: mod copy](a: T, b: T, right: bool) -> T {
    if right { b } else { a }
}
fn grow(k: i64) -> i64 {
    if k > 100 { k } else { grow(wrapping_mul(k, 3)) }
}
fn tagged[T: mod copy](x: T, k: i64) -> i64 {
    let y: T = x;
    let z: T = id(y);
    grow(k)
}
fn first[T: mod copy](p: Pair[T]) -> T {
    p.a
}
fn early[T: mod copy](x: Option[T], k: i64) -> i64 {
    match x {
        Option::Some(v) => wrapping_add(k, 1),
        _ => {
            return 0;
        },
    }
}
fn swap[T: mod copy](p: Pair[T]) -> Pair[T] {
    Pair { a: p.b, b: p.a }
}
fn nth[T: mod copy](p: Pair[T], n: i64) -> T {
    if n == 0 {
        first(p)
    } else {
        nth(swap(p), wrapping_sub(n, 1))
    }
}
fn main() -> i64 {
    let a: i64 = pick(3, 4, true);
    let b: u8 = pick(7, 9, false);
    let c: bool = pick(true, false, true);
    let d: f64 = pick(1.5, 2.5, true);
    let e: i64 = tagged(2.0, 5);
    let f: i64 = tagged(c, 7);
    let p: Pair[i64] = Pair { a: 11, b: 13 };
    let g: i64 = nth(p, 3);
    let q: Pair[u8] = swap(Pair { a: 1, b: 2 });
    let h: i64 = id(a);
    let none: Option[u8] = Option::None;
    let k1: i64 = early(Option::Some(3), 5);
    let k2: i64 = early(none, 9);
    let dd: i64 = if d > 2.0 { 1 } else { 0 };
    let cc: i64 = if c { 1 } else { 0 };
    wrapping_add(
        wrapping_add(wrapping_add(a, widen_i64(b)), wrapping_add(cc, dd)),
        wrapping_add(wrapping_add(e, f), wrapping_add(wrapping_add(g, h), wrapping_add(widen_i64(q.a), wrapping_add(k1, k2)))),
    )
}
";

/// Of the functions emitted from Vesper, the generic instances (#2715).
static INSTANCES: AtomicU64 = AtomicU64::new(0);

#[test]
fn vesper_generic_instances_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(GENERIC_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the generic program does not build: {e}");
        }
        let before = INSTANCES.load(Ordering::Relaxed);
        let total = both("generic_instances", &checked.world, true);
        let instances = INSTANCES.load(Ordering::Relaxed) - before;
        eprintln!(
            "generic_instances: {}; {instances} generic instances emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let runs = if cross() { 1 } else { 2 };
        let min_instances = MIN_GENERIC_INSTANCES * runs;
        assert!(
            instances >= min_instances,
            "only {instances} generic instances came from Vesper (expected >= {min_instances})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `GENERIC_SOURCE`'s scalar instances (`id` at three types, `pick` at
/// four) at both optimizer settings, once per comparison (a JIT-running
/// host compares each setting twice). The `Pair` instances wait on plain
/// generic products in the planner (#2689).
const MIN_GENERIC_INSTANCES: u64 = 16;

// #2653: a slice's `try_get` fused with its block's `match`
// (`seq_native::fused_reads`): the bounds check and element address in
// variables, the arms' tests on the check and `Some(x)` loading the
// element.
const FUSED_TRY_GET: &str = "
fn byte(in s: Slice[u8], i: u64) -> u8 {
    match s.try_get(i) {
        Option::Some(b) => b,
        Option::None => 0,
    }
}
fn word(in s: Slice[u64], i: u64) -> u64 {
    match s.try_get(i) {
        Option::None => 5,
        Option::Some(v) => v,
    }
}
fn has(in s: Slice[u32], i: u64) -> bool {
    match s.try_get(i) {
        Option::Some(_) => true,
        _ => false,
    }
}
fn half_or(in s: Slice[u16], i: u64, d: u64) -> u64 {
    match s.try_get(i) {
        Option::Some(h) => wrapping_add(widen_u64(h), d),
        _ => d,
    }
}
fn real(in s: Slice[f64], i: u64) -> f64 {
    match s.try_get(i) {
        Option::Some(x) => x * 2.0,
        Option::None => 0.5,
    }
}
fn main() -> i64 {
    let mut bytes: ChunkSeq[u8] = ChunkSeq::new[u8]();
    bytes.push(7);
    bytes.push(9);
    let mut words: ChunkSeq[u64] = ChunkSeq::new[u64]();
    words.push(11);
    let mut quads: ChunkSeq[u32] = ChunkSeq::new[u32]();
    quads.push(3);
    let mut halves: ChunkSeq[u16] = ChunkSeq::new[u16]();
    halves.push(300);
    let mut reals: ChunkSeq[f64] = ChunkSeq::new[f64]();
    reals.push(1.25);
    let a = widen_u64(byte(in bytes.as_slice(), 1)) ^ widen_u64(byte(in bytes.as_slice(), 4));
    let b = word(in words.as_slice(), 0) ^ word(in words.as_slice(), 2);
    let c = if has(in quads.as_slice(), 0) && !has(in quads.as_slice(), 1) { 13 } else { 17 };
    let d = half_or(in halves.as_slice(), 0, 1) ^ half_or(in halves.as_slice(), 3, 2);
    let e = if real(in reals.as_slice(), 0) > real(in reals.as_slice(), 1) { 19 } else { 23 };
    wrapping_i64(a ^ b ^ c ^ d ^ e)
}
";

/// `FUSED_TRY_GET`'s five functions, both settings, both comparisons of
/// a JIT-running host.
const MIN_FUSED_TRY_GET: u64 = 20;

#[test]
fn vesper_fused_try_get_matches_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FUSED_TRY_GET);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the fused try_get program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("fused_try_get", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "fused_try_get: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_FUSED_TRY_GET / 2
        } else {
            MIN_FUSED_TRY_GET
        };
        assert!(
            emitted >= min_emitted,
            "fused try_get functions should come from Vesper (expected >= {min_emitted}, got {emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Array locals and parameters (#2820, part of #1509): elements of an `in`
/// array parameter, of a local array and of an array field read in place
/// (`read_in_place`); element writes `a[i] = v` and `a.set(i, v)` into a
/// local array or an array field, whose pair is not built (`written_pair`);
/// struct elements, copied out and in; and indexes `index_below` proves in
/// bounds (a literal, a mask or a remainder by one), which have no check;
/// and compound element writes, checked where they may overflow (`add_all`,
/// `signed_down`, `report_add`). Narrow elements (`[u8; 32]`, `[i8; 4]`,
/// `[u16; 4]`) are narrowed after each load and before each store, the way
/// the walk coerces them (`digest_byte`, `digest_mark`, `digest_bump`,
/// `signed_bytes`, `narrow_sum`). A mask wider than the array (`wide_mask`)
/// stays with the walk.
const ARRAYS: &str = "
fn total(in xs: [u64; 16]) -> u64 {
    let mut s: u64 = 0;
    for i in 0..16 {
        s = wrapping_add(s, xs[i]);
    }
    s
}
fn pick(in xs: [u64; 4], i: u64) -> u64 eff [Fail[RuntimeError]] {
    xs[i]
}
fn pick_safe(xs: [u64; 4], i: u64) -> u64 {
    if i < 4 { xs[i] } else { 0 }
}
fn fill(n: u64) -> u64 {
    let mut a: [u64; 8] = [0; 8];
    for i in 0..8 {
        a[i] = wrapping_mul(n, i);
    }
    if n < 8 { a[n] } else { 0 }
}
fn put(n: u64, at: u64) -> u64 eff [Fail[RuntimeError]] {
    let mut a: [u64; 4] = [1, 2, 3, 4];
    a.set(at, n);
    a[0]
}
fn bump(n: u64) -> u64 {
    let mut a: [u64; 4] = [1, 2, 3, 4];
    for i in 0..4 {
        a[i] = wrapping_add(a[i], n);
    }
    a[3]
}
fn add_all(n: u64) -> u64 eff [Fail[ArithOverflow]] {
    let mut a: [u64; 4] = [1, 2, 3, 4];
    for i in 0..4 {
        a[i] += n;
    }
    a[3]
}
copy struct Report {
    id: u64,
    words: [u64; 4],
    pair: (u64, u64)
}
fn report_new(id: u64) -> Report {
    Report { id: id, words: [0; 4], pair: (1, 2) }
}
fn report_word(in r: Report, i: u64) -> u64 {
    if i < 4 { r.words[i] } else { r.id }
}
fn report_set(inout r: Report, at: u64, v: u64) eff [Fail[RuntimeError]] {
    r.words.set(at, v);
}
fn report_put(inout r: Report, at: u64, v: u64) {
    if at < 4 {
        r.words[at] = v;
    }
}
fn reversed(in xs: [u64; 4]) -> [u64; 4] {
    let mut r#out: [u64; 4] = [0; 4];
    for i in 0..4 {
        r#out[i] = xs[3 - i];
    }
    r#out
}
copy struct Block {
    lo: u64,
    hi: u64
}
copy struct Board {
    len: u64,
    blocks: [Block; 4]
}
fn board_new() -> Board {
    Board { len: 0, blocks: [Block { lo: 0, hi: 0 }; 4] }
}
fn board_covered(in b: Board) -> u64 {
    let mut s: u64 = 0;
    for i in 0..4 {
        if i < b.len {
            let x = b.blocks[i];
            s = wrapping_add(s, wrapping_sub(x.hi, x.lo));
        }
    }
    s
}
fn board_put(inout b: Board, at: u64, lo: u64, hi: u64) {
    if at < 4 {
        b.blocks[at] = Block { lo: lo, hi: hi };
    }
}
fn board_shift(inout b: Board) {
    for i in 0..3 {
        b.blocks[i] = b.blocks[i + 1];
    }
}
fn masked_put(inout b: Board, at: u64, lo: u64) {
    b.blocks[at & 3] = Block { lo: lo, hi: lo };
}
fn rem_pick(in xs: [u64; 4], i: u64) -> u64 {
    xs[i % 4]
}
fn wide_mask(in xs: [u64; 4], i: u64) -> u64 eff [Fail[RuntimeError]] {
    xs[i & 7]
}
fn report_add(inout r: Report, at: u64, v: u64) eff [Fail[ArithOverflow], Fail[RuntimeError]] {
    r.words[at] += v;
}
fn signed_down(n: i64) -> i64 eff [Fail[ArithOverflow]] {
    let mut a: [i64; 2] = [5, 6];
    for i in 0..2 {
        a[i] -= n;
        a[i] *= 2;
    }
    a[1]
}
copy struct Digest {
    len: u64,
    hash: [u8; 32]
}
fn digest_new(len: u64) -> Digest {
    Digest { len: len, hash: [0; 32] }
}
fn digest_byte(in d: Digest, i: u64) -> u64 {
    if i < 32 { widen_u64(d.hash[i]) } else { d.len }
}
fn digest_mark(inout d: Digest, at: u64, b: u8) {
    d.hash[at & 31] = b;
    d.hash[0] = 255;
}
fn digest_bump(inout d: Digest, at: u64) eff [Fail[ArithOverflow], Fail[RuntimeError]] {
    d.hash[at] += 200;
}
fn signed_bytes(i: u64) -> i64 eff [Fail[ArithOverflow]] {
    let mut a: [i8; 4] = [-3, 4, -5, 6];
    for j in 0..4 {
        a[j] -= 100;
    }
    if i < 4 { widen_i64(a[i]) } else { 0 }
}
fn narrow_sum(in xs: [u16; 4]) -> u64 {
    let mut s: u64 = 0;
    for i in 0..4 {
        s = wrapping_add(s, widen_u64(xs[i]));
    }
    s
}
fn digest_run(i: u64) -> u64 {
    let mut d = digest_new(i);
    digest_mark(inout d, i, 7);
    let a = handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { digest_bump(inout d, i); 1 } with { return v => v, raise(x, k) => 5050, } } with { return v => v, raise(x, k) => 5151, };
    let b = handle Fail[ArithOverflow] in { wrapping_u64(signed_bytes(i)) } with { return v => v, raise(x, k) => 5252, };
    let hs: [u16; 4] = [1, 65535, 3, 4];
    wrapping_add(wrapping_add(a, b), wrapping_add(digest_byte(d, i), wrapping_add(digest_byte(d, 0), narrow_sum(hs))))
}
fn caught(i: u64) -> u64 {
    let ys: [u64; 4] = [1, 2, 3, 4];
    let a = handle Fail[RuntimeError] in { pick(ys, i) } with { return v => v, raise(e, k) => 4242, };
    let b = handle Fail[RuntimeError] in { put(9, i) } with { return v => v, raise(e, k) => 4343, };
    let c = handle Fail[ArithOverflow] in { add_all(i) } with { return v => v, raise(e, k) => 4444, };
    let mut r = report_new(i);
    report_put(inout r, i, 5);
    let d = handle Fail[RuntimeError] in { report_set(inout r, i, 6); 0 } with { return v => v, raise(e, k) => 4545, };
    let e = wrapping_add(report_word(r, i), reversed(ys)[0]);
    let mut g = board_new();
    board_put(inout g, 0, 1, i);
    board_put(inout g, 1, 2, 9);
    board_shift(inout g);
    masked_put(inout g, i, 3);
    let e = wrapping_add(e, board_covered(g));
    let e = wrapping_add(e, rem_pick(ys, i));
    let e = wrapping_add(e, handle Fail[ArithOverflow] in { wrapping_u64(signed_down(wrapping_i64(i))) } with { return v => v, raise(x, k) => 4747, });
    let e = wrapping_add(e, handle Fail[ArithOverflow] in { handle Fail[RuntimeError] in { report_add(inout r, i, 18446744073709551615); r.words[0] } with { return v => v, raise(x, k) => 4848, } } with { return v => v, raise(x, k) => 4949, });
    let e = wrapping_add(e, handle Fail[RuntimeError] in { wide_mask(ys, i) } with { return v => v, raise(x, k) => 4646, });
    wrapping_add(wrapping_add(a, wrapping_add(b, c)), wrapping_add(d, e))
}
fn main() -> u64 {
    let xs: [u64; 16] = [7; 16];
    let ys: [u64; 4] = [1, 2, 3, 4];
    let sum = wrapping_add(total(xs), wrapping_add(pick_safe(ys, 2), wrapping_add(fill(3), bump(5))));
    let sum = wrapping_add(sum, wrapping_add(digest_run(0), wrapping_add(digest_run(3), digest_run(40))));
    wrapping_add(sum, wrapping_add(caught(1), caught(7)))
}
";

#[test]
fn vesper_array_elements_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(ARRAYS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("arrays", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "arrays: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // total, pick, pick_safe, fill, put, bump, report_new, report_word,
        // report_set, report_put, reversed, board_new, board_covered,
        // board_put, board_shift, masked_put, rem_pick, add_all, signed_down,
        // report_add, digest_byte, digest_mark, digest_bump, signed_bytes and
        // narrow_sum, at least once in each build.
        let min_emitted = if cross() { 25 } else { 50 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} array functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Unit arms and enums whose payload struct has an enum field (#2873): an
/// arm `Option::None => ()` builds the empty tuple, which is the unit value
/// (bbr `ack_check`); an `Option[Spec]` whose `Spec` holds an `Option[u32]`
/// is kept in memory and copied by words like any other payload (tcp's
/// `Tcb.pending_rst: Option[RstSpec]`).
const UNIT_AND_NESTED_ENUMS: &str = "
copy struct Spec {
    port: u16,
    seq: u32,
    ack: Option[u32]
}
fn spec_new(seq: u32, has: bool) -> Option[Spec] {
    if has {
        Option::Some(Spec { port: 7, seq: seq, ack: Option::Some(seq) })
    } else {
        Option::None
    }
}
fn spec_seq(s: Option[Spec]) -> u64 {
    match s {
        Option::Some(x) => widen_u64(x.seq),
        Option::None => 0,
    }
}
fn spec_or(s: Option[Spec], d: Option[Spec]) -> Option[Spec] {
    match s {
        Option::Some(x) => Option::Some(x),
        Option::None => d,
    }
}
fn unit_arm(x: Option[u64]) -> u64 {
    let mut n: u64 = 1;
    match x {
        Option::Some(v) => {
            n = v;
        },
        Option::None => (),
    }
    n
}
fn main() -> u64 {
    let a = wrapping_add(spec_seq(spec_new(5, true)), spec_seq(spec_new(1, false)));
    let b = spec_seq(spec_or(spec_new(0, false), spec_new(9, true)));
    wrapping_add(wrapping_add(a, b), wrapping_add(unit_arm(Option::Some(3)), unit_arm(Option::None)))
}
";

#[test]
fn vesper_unit_arms_and_nested_enums_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(UNIT_AND_NESTED_ENUMS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("unit and nested enums", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "unit and nested enums: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 5 } else { 10 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `String` building in the body hook (#2653): an empty literal in a
/// local's storage, `reserve` on it (through the sequence runtime when it
/// grows), and the string returned through the result pointer, as the
/// prelude's `String::with_capacity`.
const STR_BUILD: &str = "
fn with_room(n: u64) -> String {
    let mut s = \"\";
    s.reserve(n);
    s
}
fn reserved(n: u64) -> u64 {
    let s = with_room(n);
    s.len()
}
fn main() -> i64 {
    let a = with_room(4);
    let b = with_room(100);
    wrapping_i64(a.len() ^ reserved(7) ^ b.len())
}
";

#[test]
fn vesper_string_building_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(STR_BUILD);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("str_build", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "str_build: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_STR_BUILD_EMITTED / 2
        } else {
            MIN_STR_BUILD_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} string building functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// An owned `String` local is a drop slot of its own header
/// (`SeqDrop::Str`): bound from a call's result, freed at each exit, and
/// two in one function.
const STR_OWNED_SLOTS: &str = "
fn with_room(n: u64) -> String {
    let mut s = \"\";
    s.reserve(n);
    s
}
fn reserved(n: u64) -> u64 {
    let s = with_room(n);
    s.len()
}
fn pair(n: u64) -> u64 {
    let a = with_room(n);
    let b = with_room(wrapping_add(n, 100));
    wrapping_add(a.len(), b.len())
}
fn early(n: u64) -> u64 {
    let s = with_room(n);
    if n > 5 {
        return s.len();
    }
    wrapping_add(s.len(), 1)
}
fn looped(n: u64) -> u64 {
    let mut total: u64 = 0;
    for i in 0..n {
        let s = with_room(i);
        total = wrapping_add(total, s.len());
    }
    total
}
fn main() -> i64 {
    wrapping_i64(reserved(7) ^ pair(3) ^ early(2) ^ early(9) ^ looped(5))
}
";

/// `STR_OWNED_SLOTS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_STR_OWNED_SLOTS_EMITTED: u64 = 10;

#[test]
fn vesper_owned_string_drop_slots_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(STR_OWNED_SLOTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("str_owned_slots", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "str_owned_slots: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_STR_OWNED_SLOTS_EMITTED / 2
        } else {
            MIN_STR_OWNED_SLOTS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} owned string slot functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// The sample std driver (crates/vesper-std-driver, #1125) over
/// @vesper-std/fs, process and env, built from `run` (#2751).
#[test]
fn vesper_bodies_of_the_std_driver_match() {
    big_stack(|| {
        vesper();
        // Checked for the triple `checked_bodies` builds the objects for,
        // so the std libraries' `.vsys` sources match it on a cross job.
        let checked = vesper_codegen_swap_test::foreign_package_for(
            &check_harness::repo(),
            "crates/vesper-std-driver/vesper",
            Some(body_target()),
        );
        let (total, emitted) = checked_bodies(&checked, "run", "stddriver");
        eprintln!(
            "std driver bodies: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert_eq!(total.worlds, 2, "{}", total.summary());
        assert!(
            emitted >= MIN_STD_DRIVER_BODIES,
            "only {emitted} std driver bodies came from Vesper (expected >= {MIN_STD_DRIVER_BODIES})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `STR_BUILD`'s functions emitted from Vesper on this test's thread, both
/// settings, both comparisons of a JIT-running host.
const MIN_STR_BUILD_EMITTED: u64 = 4;

/// The std driver's bodies emitted from Vesper, both settings (of 368).
const MIN_STD_DRIVER_BODIES: u64 = 198;

/// Match arms of integer, `Bool` and wide literals whose arm `Bind`s bind
/// nothing (#2830), the shapes of the std driver's `errno_kind`,
/// `open_flags` and `stat_word`.
const LITERAL_ARMS: &str = "
const OS: u64 = 1;
const O_WRONLY: i32 = 1;
const O_CREAT: i32 = 64;
const O_EXCL: i32 = 128;
const O_APPEND: i32 = 1024;
const O_CLOEXEC: i32 = 524288;
struct Pair {
    a: u64,
    b: u64,
}
fn errno_kind(e: u32) -> u32 {
    if OS == 3 {
        return match e {
            2 => 1,
            5 => 2,
            _ => 13,
        };
    }
    match e {
        2 => 3,
        13 => 4,
        _ => 9,
    }
}
fn open_flags(mode: u32) -> i32 {
    let f = match mode {
        0 => 0,
        1 => O_WRONLY | O_CREAT,
        2 => O_WRONLY | O_CREAT | O_EXCL,
        _ => O_WRONLY | O_APPEND | O_CREAT,
    };
    f | O_CLOEXEC
}
fn pair_word(in p: Pair, i: u64) -> u64 {
    match i {
        0 => p.a,
        1 => p.b,
        _ => 0,
    }
}
fn byte_class(b: u8) -> i64 {
    match b {
        95 => 1,
        48 => 2,
        _ => 0,
    }
}
fn flag_word(c: bool) -> i64 {
    match c {
        true => 5,
        false => 7,
    }
}
fn wide_class(x: i128) -> i64 {
    match x {
        0 => 1,
        7 => 2,
        _ => 3,
    }
}
fn main() -> i64 {
    let p = Pair { a: 3, b: 4 };
    let k: u32 = errno_kind(2) ^ errno_kind(13) ^ errno_kind(40);
    let f: i32 = open_flags(0) ^ open_flags(2) ^ open_flags(9);
    let w: u64 = pair_word(in p, 1) ^ pair_word(in p, 5);
    let c: i64 = byte_class(95) ^ byte_class(1) ^ flag_word(true) ^ wide_class(widen_i128(7));
    widen_i64(k) ^ widen_i64(f) ^ wrapping_i64(w) ^ c
}
";

#[test]
fn vesper_literal_match_arms_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(LITERAL_ARMS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("literal_arms", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "literal_arms: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // 50 with the literal arm binds, 24 without them (#2830).
        let min_emitted = if cross() { 24 } else { 48 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} literal-arm functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A `match` on text with string literal arms in the body hook: each arm
/// compares the scrutinee's bytes with the literal (`pattern_condition`).
const STRING_ARMS: &str = "
fn table_kind(in name: String) -> i64 {
    match name {
        \"anvil_test_table\" => 1,
        \"\" => 2,
        \"x\" => 3,
        _ => 0,
    }
}
fn is_table(in name: String) -> bool {
    match name {
        \"a_table\" => true,
        \"b_table\" => true,
        _ => false,
    }
}
fn main() -> i64 {
    let a = table_kind(\"anvil_test_table\");
    let b = table_kind(\"\") ^ table_kind(\"x\") ^ table_kind(\"anvil_test\");
    let c = if is_table(\"b_table\") { 5 } else { 0 };
    a ^ b ^ c
}
";

/// Functions of `STRING_ARMS` emitted from Vesper (4 without the string arm).
const STRING_ARMS_MIN_EMITTED: u64 = 12;

#[test]
fn vesper_string_match_arms_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(STRING_ARMS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("string_arms", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "string_arms: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= STRING_ARMS_MIN_EMITTED,
            "only {emitted} string-arm functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `ChunkSeq::with_capacity` in the body hook (#2653): a fresh sequence
/// from the sequence runtime (`seq_make`), of word and byte elements,
/// pushed to and dropped, or returned.
const SEQ_CAPACITY: &str = "
fn sized_seq(n: u64) -> u64 {
    let mut s = ChunkSeq::with_capacity[u64](n);
    s.push(n);
    s.push(1);
    s.len()
}
fn bytes_room(n: u64) -> u64 {
    let mut s = ChunkSeq::with_capacity[u8](n);
    s.push(7);
    s.len()
}
fn made(n: u64) -> ChunkSeq[u64] {
    if n > 1000 {
        return made(wrapping_sub(n, 1000));
    }
    let mut s = ChunkSeq::with_capacity[u64](n);
    s.push(n);
    s
}
fn main() -> i64 {
    let m = made(3);
    wrapping_i64(sized_seq(4) ^ bytes_room(2) ^ m.len())
}
";

#[test]
fn vesper_seq_capacity_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SEQ_CAPACITY);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("seq_capacity", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "seq_capacity: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_SEQ_CAPACITY_EMITTED / 2
        } else {
            MIN_SEQ_CAPACITY_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} with_capacity functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `SEQ_CAPACITY`'s functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_SEQ_CAPACITY_EMITTED: u64 = 12;

/// `try_get` of a `ChunkSeq` in the body hook (#2653): fused with its
/// `match` (`byte_at`) and kept as `Option` words (`word_at`), and a
/// slice's kept as words (`small_at`).
const CHUNK_TRY_GET: &str = "
fn byte_at(in s: ChunkSeq[u8], i: u64) -> u8 {
    match s.try_get(i) {
        Option::Some(b) => b,
        Option::None => 0,
    }
}
fn word_at(in s: ChunkSeq[u64], i: u64) -> Option[u64] {
    s.try_get(i)
}
fn small_at(in s: Slice[u16], i: u64) -> Option[u16] {
    s.try_get(i)
}
fn main() -> i64 {
    let mut s: ChunkSeq[u8] = ChunkSeq::new[u8]();
    s.push(37);
    let mut q: ChunkSeq[u64] = ChunkSeq::new[u64]();
    q.push(5);
    let mut h: ChunkSeq[u16] = ChunkSeq::new[u16]();
    h.push(300);
    let w = match word_at(in q, 0) {
        Option::Some(x) => x,
        Option::None => 9,
    };
    let v = match small_at(in h.as_slice(), 1) {
        Option::Some(x) => widen_u64(x),
        Option::None => 11,
    };
    wrapping_i64(widen_u64(byte_at(in s, 0)) ^ widen_u64(byte_at(in s, 4)) ^ w ^ v)
}
";

#[test]
fn vesper_chunk_try_get_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(CHUNK_TRY_GET);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("chunk_try_get", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "chunk_try_get: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_CHUNK_TRY_GET_EMITTED / 2
        } else {
            MIN_CHUNK_TRY_GET_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} try_get functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `CHUNK_TRY_GET`'s functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_CHUNK_TRY_GET_EMITTED: u64 = 12;

/// A sequence drop slot of copy structs (#2767, ignis's `assemble`):
/// freeing it frees no elements, as for scalars, in the local and as a
/// borrowed parameter.
const STRUCT_SEQ_DROPS: &str = "
copy struct Pos {
    a: u32,
    b: u32,
}

fn size_of(in ps: ChunkSeq[Pos]) -> u64 {
    ps.len()
}

fn count_pos(n: u64) -> u64 {
    let ps: ChunkSeq[Pos] = ChunkSeq::new[Pos]();
    wrapping_add(size_of(in ps), n)
}

fn main() -> i64 {
    wrapping_i64(count_pos(3))
}
";

#[test]
fn vesper_struct_seq_drops_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(STRUCT_SEQ_DROPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("struct_seq_drops", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "struct_seq_drops: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_STRUCT_SEQ_DROPS_EMITTED / 2
        } else {
            MIN_STRUCT_SEQ_DROPS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} struct sequence functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `STRUCT_SEQ_DROPS`' functions emitted from Vesper on this test's
/// thread, both settings, both comparisons of a JIT-running host.
const MIN_STRUCT_SEQ_DROPS_EMITTED: u64 = 6;

/// Reads `bounds_hoist` proves in bounds (#2653): a `try_get` of a slice
/// kept as `Option` words and one of a `ChunkSeq` fused with its `match`
/// (`Hoisted(TryGet)`), and a slice index (`Hoisted(Get)`), each with no
/// bounds check on the optimize path.
const HOISTED_READS: &str = "
fn sum_bytes(in s: Slice[u8]) -> u64 {
    let mut acc: u64 = 0;
    let mut i: u64 = 0;
    loop {
        if i >= s.len() {
            break;
        }
        let b = match s.try_get(i) {
            Option::Some(x) => widen_u64(x),
            Option::None => 0,
        };
        acc = wrapping_add(acc, b);
        i = wrapping_add(i, 1);
    }
    acc
}

fn sum_words(in s: ChunkSeq[u64]) -> u64 {
    let mut acc: u64 = 0;
    for i in 0..s.len() {
        match s.try_get(i) {
            Option::Some(x) => {
                acc = wrapping_add(acc, x);
            },
            Option::None => (),
        }
    }
    acc
}

fn sum_index(in s: Slice[u32]) -> u64 eff [Fail[RuntimeError]] {
    let mut acc: u64 = 0;
    for i in 0..s.len() {
        acc = wrapping_add(acc, widen_u64(s[i]));
    }
    acc
}

fn sum_index_or(in s: Slice[u32]) -> u64 {
    handle Fail[RuntimeError] in {
        sum_index(in s)
    } with {
        return value => value,
        raise(error, resume) => 77,
    }
}

fn main() -> i64 {
    let mut q: ChunkSeq[u32] = ChunkSeq::new[u32]();
    q.push(6);
    q.push(9);
    let mut s: ChunkSeq[u8] = ChunkSeq::new[u8]();
    s.push(3);
    s.push(4);
    let mut w: ChunkSeq[u64] = ChunkSeq::new[u64]();
    w.push(5);
    wrapping_i64(sum_bytes(in s.as_slice()) ^ sum_words(in w) ^ sum_index_or(in q.as_slice()))
}
";

#[test]
fn vesper_hoisted_reads_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(HOISTED_READS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("hoisted_reads", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "hoisted_reads: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_HOISTED_READS_EMITTED / 2
        } else {
            MIN_HOISTED_READS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} hoisted-read functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `HOISTED_READS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host: the three
/// readers.
const MIN_HOISTED_READS_EMITTED: u64 = 12;

/// Fixed-width reads of byte slices and sequences (`SeqOp::Wide`, #2653):
/// a total little-endian word read matched at once, as check-data's
/// `Reader::word` reads, a total big-endian half read, a total read of a
/// `ChunkSeq`, and a checked read; a loop guard over the slice's length
/// proves one in bounds (`Hoisted(Wide(..))`) on the optimize path.
const WIDE_READS: &str = "
struct Reader {
    pos: u64,
}

fn word(inout r: Reader, in bytes: Slice[u8]) -> u64 {
    let value = match bytes.try_read_u64_le(r.pos) {
        Option::Some(value) => value,
        Option::None => 0,
    };
    r.pos = wrapping_add(r.pos, 8);
    value
}

fn half(in bytes: Slice[u8], at: u64) -> u64 {
    match bytes.try_read_u16_be(at) {
        Option::Some(v) => widen_u64(v),
        Option::None => 7,
    }
}

fn quarter(in s: ChunkSeq[u8], at: u64) -> u64 {
    match s.try_read_u32_le(at) {
        Option::Some(v) => widen_u64(v),
        Option::None => 9,
    }
}

fn checked(in bytes: Slice[u8], at: u64) -> u64 eff [Fail[RuntimeError]] {
    widen_u64(bytes.read_u32_be(at))
}

fn checked_or(in bytes: Slice[u8], at: u64) -> u64 {
    handle Fail[RuntimeError] in {
        checked(in bytes, at)
    } with {
        return value => value,
        raise(error, resume) => 77,
    }
}

fn main() -> i64 {
    let mut s: ChunkSeq[u8] = ChunkSeq::new[u8]();
    s.push(1);
    s.push(2);
    s.push(3);
    s.push(250);
    s.push(5);
    s.push(6);
    s.push(7);
    s.push(8);
    s.push(9);
    s.push(10);
    s.push(11);
    s.push(200);
    let mut r = Reader { pos: 0 };
    let a = word(inout r, in s.as_slice());
    let b = word(inout r, in s.as_slice());
    let c = half(in s.as_slice(), 3) ^ half(in s.as_slice(), 11);
    let d = quarter(in s, 2) ^ quarter(in s, 10);
    let e = checked_or(in s.as_slice(), 1) ^ checked_or(in s.as_slice(), 10);
    wrapping_i64(a ^ b ^ c ^ d ^ e)
}
";

#[test]
fn vesper_wide_reads_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(WIDE_READS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("wide_reads", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "wide_reads: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_WIDE_READS_EMITTED / 2
        } else {
            MIN_WIDE_READS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} wide-read functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `WIDE_READS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_WIDE_READS_EMITTED: u64 = 16;

/// `inout` struct and slice places lent on to a direct call (#2829): a
/// struct parameter (`bump_twice`), a struct field of one (`outer_bump`),
/// a struct local (`local_bump`) and a slice parameter (`fill_on`,
/// `sum_on`), each passed the address of its place (`Codegen::address`).
/// A struct with a sequence field lent through a wrapper the inliner
/// folds away (`bag_wrap`, whose read of `b` is left dead), and lent
/// beside a slice `in` argument (`bag_add_on`). An `inout` slice's
/// element stores (`put_first`'s `set`, `put_at`'s and `put_both`'s
/// `try_set`) through its view, and its other sequence operations
/// (`peek`'s `len`, `set` and `get`).
const INOUT_LENDS: &str = "
copy struct Cursor {
    at: u64,
    hits: u64
}
copy struct Outer {
    id: u64,
    cur: Cursor
}
fn bump(inout c: Cursor, by: u64) {
    c.at = wrapping_add(c.at, by);
    c.hits = wrapping_add(c.hits, 1);
}
fn bump_twice(inout c: Cursor) {
    bump(inout c, 1);
    bump(inout c, 2);
}
fn outer_bump(inout o: Outer) {
    let by = o.id;
    bump(inout o.cur, by);
}
fn local_bump(n: u64) -> u64 {
    let mut c = Cursor { at: n, hits: 0 };
    bump(inout c, 3);
    bump_twice(inout c);
    wrapping_add(c.at, c.hits)
}
fn put_first(inout xs: Slice[u64], v: u64) eff [Fail[RuntimeError]] {
    xs.set(0, v);
}
fn put_at(inout w: Slice[u8], i: u64, v: u8) -> bool {
    w.try_set(i, v)
}
fn put_both(inout w: Slice[u8], v: u8) -> u64 {
    let a = if put_at(inout w, 0, v) { 1 } else { 0 };
    let b = if w.try_set(9, v) { 2 } else { 0 };
    wrapping_add(a, b)
}
fn peek(inout xs: Slice[u64]) -> u64 eff [Fail[RuntimeError]] {
    let n = xs.len();
    xs.set(0, n);
    let f = xs.get(0);
    wrapping_add(f, xs.len())
}
fn fill_on(inout xs: Slice[u64], v: u64) eff [Fail[RuntimeError]] {
    put_first(inout xs, v);
}
fn total_of(inout xs: Slice[u64]) -> u64 eff [Fail[RuntimeError]] {
    let mut s: u64 = 0;
    for i in 0..xs.len() {
        s = wrapping_add(s, xs.get(i));
    }
    s
}
fn sum_on(inout xs: Slice[u64]) -> u64 eff [Fail[RuntimeError]] {
    total_of(inout xs)
}
fn lent(n: u64) -> u64 eff [Fail[RuntimeError]] {
    let mut v = ChunkSeq::new[u64]();
    v.push(5);
    v.push(n);
    fill_on(inout v.as_slice_mut(), 9);
    let mut bytes = ChunkSeq::new[u8]();
    bytes.push(1);
    bytes.push(2);
    let put = put_both(inout bytes.as_slice_mut(), 7);
    v.push(put);
    let pk = peek(inout v.as_slice_mut());
    v.push(pk);
    sum_on(inout v.as_slice_mut())
}
struct Bag {
    items: ChunkSeq[u64],
    count: u64
}
fn bag_count(inout b: Bag, k: u64) -> u64 {
    b.count = wrapping_add(b.count, k);
    b.count
}
fn bag_wrap(inout b: Bag) -> u64 {
    bag_count(inout b, 2)
}
fn bag_add(inout b: Bag, in xs: Slice[u64]) -> u64 {
    for i in 0..xs.len() {
        b.count = wrapping_add(b.count, i);
    }
    b.count
}
fn bag_add_on(inout b: Bag, in xs: Slice[u64], k: u64) -> u64 {
    let r = bag_add(inout b, in xs);
    let q = bag_add(inout b, in xs);
    wrapping_add(wrapping_add(r, q), k)
}
fn main() -> u64 {
    let mut o = Outer { id: 7, cur: Cursor { at: 1, hits: 0 } };
    outer_bump(inout o);
    let mut b = Bag { items: ChunkSeq::new[u64](), count: 1 };
    let mut vs = ChunkSeq::new[u64]();
    vs.push(4);
    vs.push(5);
    let bc = wrapping_add(bag_wrap(inout b), bag_add_on(inout b, in vs.as_slice(), 3));
    let s = handle Fail[RuntimeError] in { lent(6) } with { return v => v, raise(e, k) => 4141, };
    wrapping_add(wrapping_add(local_bump(4), s), wrapping_add(o.cur.at, wrapping_add(o.cur.hits, bc)))
}
";

#[test]
fn vesper_inout_lends_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(INOUT_LENDS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("inout_lends", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "inout_lends: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // bump, bump_twice, outer_bump, local_bump, put_first, fill_on,
        // sum_on, put_at, put_both, peek, bag_count, bag_wrap, bag_add and
        // bag_add_on, at least once in each build.
        let min_emitted = if cross() { 14 } else { 28 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} inout-lend functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Calls that lend `inout` places and return a struct, tuple or enum
/// (#2962): a two-word struct and a tuple the callee returns in registers
/// (`WORDS_CALL`), a four-word struct and an enum written through the
/// result pointer (`SRET_CALL`), one beside a scalar local lent `inout`,
/// and a call whose result is the caller's own result (`home_pair`).
/// A `ChunkSeq` local or parameter lent `inout` (`grow_on`, `grow_local`)
/// is lent its handle word's address, as a scalar local is. A scalar
/// handed on `sink` (`eat_on`) is passed as an `in` one is. A struct that
/// holds a sequence (`make_bin`) is written to zeroed storage
/// (`ZEROED_CALL`), its result home (`wrap_bin`) or its field home
/// (`hold`).
const INOUT_RESULTS: &str = "
copy struct Pair {
    a: u64,
    b: u64
}
copy struct Quad {
    a: u64,
    b: u64,
    c: u64,
    d: u64
}
copy enum Pick {
    At {
        x: u64,
        y: u64,
        z: u64
    },
    Miss(u64)
}
copy struct Counter {
    n: u64,
    total: u64
}
fn take_pair(inout c: Counter, k: u64) -> Pair {
    c.n = wrapping_add(c.n, 1);
    Pair { a: c.n, b: k }
}
fn take_quad(inout c: Counter, k: u64) -> Quad {
    c.total = wrapping_add(c.total, k);
    Quad { a: c.n, b: k, c: c.total, d: 7 }
}
fn take_tuple(inout c: Counter, k: u64) -> (u64, u64) {
    c.n = wrapping_mul(c.n, 3);
    (c.n, k)
}
fn pick(inout c: Counter, k: u64) -> Pick {
    c.n = wrapping_add(c.n, k);
    if k > c.total {
        Pick::Miss(k)
    } else {
        Pick::At { x: c.n, y: k, z: c.total }
    }
}
fn bump_pair(inout x: u64, by: u64) -> Pair {
    x = wrapping_add(x, by);
    Pair { a: x, b: by }
}
fn home_pair(inout c: Counter, k: u64) -> Pair {
    take_pair(inout c, k)
}
fn home_quad(inout c: Counter, k: u64) -> Quad {
    take_quad(inout c, k)
}
fn use_all(n: u64) -> u64 {
    let mut c = Counter { n: n, total: 1 };
    let p = take_pair(inout c, n);
    let q = take_quad(inout c, 5);
    let (i, j) = take_tuple(inout c, 2);
    let mut x = n;
    let r = bump_pair(inout x, 4);
    let s = match pick(inout c, n) {
        Pick::At { x, y, z } => wrapping_add(x, wrapping_add(y, z)),
        Pick::Miss(v) => v,
    };
    let h = home_pair(inout c, 9);
    let g = home_quad(inout c, 3);
    let t = wrapping_add(wrapping_add(p.a, p.b), wrapping_add(q.c, q.d));
    let u = wrapping_add(wrapping_add(i, j), wrapping_add(r.a, x));
    let v = wrapping_add(wrapping_add(h.a, g.b), wrapping_add(c.n, c.total));
    wrapping_add(wrapping_add(t, u), wrapping_add(s, v))
}
fn grow(inout xs: ChunkSeq[u64], v: u64) -> u64 {
    xs.push(v);
    xs.push(wrapping_add(v, 1));
    xs.len()
}
fn grow_on(inout xs: ChunkSeq[u64], inout total: u64, v: u64) -> u64 {
    let a = grow(inout xs, v);
    total = wrapping_add(total, a);
    let b = grow(inout xs, total);
    wrapping_add(a, b)
}
fn grow_local(n: u64) -> u64 {
    let mut xs = ChunkSeq::new[u64]();
    let mut total: u64 = 1;
    let a = grow_on(inout xs, inout total, n);
    wrapping_add(wrapping_add(a, total), xs.len())
}
fn eat(sink v: u64, k: u64) -> u64 {
    wrapping_add(wrapping_mul(v, 5), k)
}
fn eat_on(n: u64) -> u64 {
    let v = wrapping_mul(n, 3);
    let w = eat(sink v, 2);
    wrapping_add(w, eat(sink n, 1))
}
struct Bin {
    items: ChunkSeq[u64],
    n: u64
}
struct Holder {
    bin: Bin,
    k: u64
}
fn make_bin(n: u64) -> Bin {
    let mut items = ChunkSeq::new[u64]();
    items.push(n);
    items.push(wrapping_add(n, 1));
    Bin { items: items, n: n }
}
fn wrap_bin(n: u64) -> Bin {
    make_bin(wrapping_mul(n, 2))
}
fn hold(n: u64) -> Holder {
    Holder { bin: make_bin(n), k: 3 }
}
fn bin_sum(n: u64) -> u64 {
    let b = make_bin(n);
    let w = wrap_bin(n);
    let h = hold(n);
    wrapping_add(wrapping_add(b.n, b.items.len()), wrapping_add(w.n, wrapping_add(h.k, h.bin.n)))
}
fn main() -> u64 {
    let s = wrapping_add(grow_local(3), wrapping_add(eat_on(4), bin_sum(5)));
    wrapping_add(wrapping_add(use_all(6), use_all(1)), s)
}
";

#[test]
fn vesper_inout_result_calls_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(INOUT_RESULTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("inout_results", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "inout_results: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= MIN_INOUT_RESULT_CALLS_EMITTED,
            "only {emitted} inout result-call functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A `fail_only` callee that borrows a struct `inout` and returns a struct
/// (the failure record follows the result storage and the arguments), called
/// from a function that raises its failure again.
const FAIL_INOUT_RESULTS: &str = "
copy enum Oops {
    Big,
    Other
}
copy struct Pair {
    a: u64,
    b: u64
}
copy struct Counter {
    n: u64,
    total: u64
}
fn take(inout c: Counter, k: u64) -> Pair eff [Fail[Oops]] {
    if k > 100 {
        Fail::raise(Oops::Big);
    }
    c.n = wrapping_add(c.n, 1);
    Pair { a: c.n, b: k }
}
fn relay(n: u64) -> u64 eff [Fail[Oops]] {
    let mut c = Counter { n: n, total: 1 };
    let p = take(inout c, n);
    let q = take(inout c, 5);
    wrapping_add(wrapping_add(p.a, p.b), wrapping_add(q.a, c.n))
}
fn main() -> u64 {
    handle Fail[Oops] in {
        wrapping_add(relay(3), relay(7))
    } with {
        return value => value,
        raise(error, resume) => 9,
    }
}
";

/// Fail-only inout calls with struct results are emitted from Vesper.
const MIN_FAIL_INOUT_RESULTS_EMITTED: u64 = 12;

#[test]
fn vesper_fail_inout_result_calls_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FAIL_INOUT_RESULTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("fail_inout_results", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "fail_inout_results: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= MIN_FAIL_INOUT_RESULTS_EMITTED,
            "only {emitted} fail-only inout result-call functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A struct handed on `sink` to a direct call: the call lends the value's
/// address and the callee owns it, as `call_function_into` passes it.
const SINK_AGGREGATE_ARGS: &str = "
struct Pair {
    a: u64,
    b: u64
}
fn eat(sink p: Pair, k: u64) -> u64 {
    wrapping_add(wrapping_add(p.a, p.b), k)
}
fn feed(n: u64) -> u64 {
    let p = Pair { a: n, b: 2 };
    let q = Pair { a: 3, b: n };
    wrapping_add(eat(sink p, 1), eat(sink q, 2))
}
fn main() -> u64 {
    wrapping_add(feed(4), feed(9))
}
";

/// Direct calls with a `sink` struct argument are emitted from Vesper.
const MIN_SINK_AGGREGATE_ARGS_EMITTED: u64 = 3;

#[test]
fn vesper_sink_aggregate_arg_calls_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SINK_AGGREGATE_ARGS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("sink_aggregate_args", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "sink_aggregate_args: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= MIN_SINK_AGGREGATE_ARGS_EMITTED,
            "only {emitted} sink-aggregate call functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A `Some(r)` arm over a sequence's struct element, where `r` is a split
/// local whose fields are read one by one: its words load from the element.
const SPLIT_ELEMENT_BIND: &str = "
copy struct Rec {
    a: u64,
    b: u64
}
fn sum_recs(in xs: ChunkSeq[Rec]) -> u64 {
    let mut s: u64 = 0;
    for k in 0..xs.len() {
        match xs.try_get(k) {
            Option::Some(r) => s = wrapping_add(s, wrapping_add(r.a, r.b)),
            Option::None => {},
        }
    }
    s
}
fn first_b(in xs: ChunkSeq[Rec]) -> u64 {
    match xs.try_get(0) {
        Option::Some(r) => r.b,
        Option::None => 0,
    }
}
fn main() -> u64 {
    let mut xs: ChunkSeq[Rec] = ChunkSeq::new[Rec]();
    for i in 0..5 {
        xs.push(Rec { a: i, b: wrapping_add(i, 7) });
    }
    wrapping_add(sum_recs(in xs), first_b(in xs))
}
";

/// Fused element binds into split locals emitted from Vesper.
const MIN_SPLIT_ELEMENT_BIND_EMITTED: u64 = 10;

#[test]
fn vesper_split_element_bind_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SPLIT_ELEMENT_BIND);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("split_element_bind", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "split_element_bind: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= MIN_SPLIT_ELEMENT_BIND_EMITTED,
            "only {emitted} split element bind functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A destructuring `let` of names that are drop slots: each slot frees what
/// it held, then holds its new value (`seq_drop_rebind`, `seq_drop_bound`).
const DESTRUCTURE_DROP_SLOTS: &str = "
struct Head {
    names: ChunkSeq[u8],
    n: u64
}
struct Dec {
    seen: u64,
    pending: bool
}
fn parse(n: u64) -> Result[Head, u64] {
    if n > 100 {
        return Result::Err(n);
    }
    let mut names = ChunkSeq::new[u8]();
    for i in 0..n {
        names.push(wrapping_u8(i));
    }
    Result::Ok(Head { names: names, n: n })
}
fn step(inout d: Dec, n: u64) -> u64 {
    let parsed = parse(n);
    match parsed {
        Result::Ok(head) => {
            d.seen = head.n;
            d.pending = true;
            1
        },
        Result::Err(e) => e,
    }
}
fn halves(n: u64) -> (ChunkSeq[u64], ChunkSeq[u64]) {
    let mut a = ChunkSeq::new[u64]();
    let mut b = ChunkSeq::new[u64]();
    for i in 0..n {
        a.push(i);
        b.push(wrapping_mul(i, 2));
    }
    (a, b)
}
fn total(n: u64) -> u64 {
    let (a, b) = halves(n);
    wrapping_add(a.len(), b.len())
}
fn peek(in r: Result[Head, u64]) -> u64 {
    match r {
        Result::Ok(head) => head.n,
        Result::Err(e) => e,
    }
}
fn main() -> u64 {
    let mut d = Dec { seen: 0, pending: false };
    let r = wrapping_add(step(inout d, 3), step(inout d, 200));
    let kept = parse(5);
    let p = wrapping_add(peek(in kept), peek(in kept));
    wrapping_add(wrapping_add(total(4), total(9)), wrapping_add(wrapping_add(r, p), d.seen))
}
";

/// Destructuring binds of drop slots emitted from Vesper.
const MIN_DESTRUCTURE_DROP_SLOTS_EMITTED: u64 = 8;

#[test]
fn vesper_destructure_drop_slots_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(DESTRUCTURE_DROP_SLOTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("destructure_drop_slots", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "destructure_drop_slots: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= MIN_DESTRUCTURE_DROP_SLOTS_EMITTED,
            "only {emitted} destructuring drop slot functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// An early `return` in a `match` arm whose value is a struct: the `return`
/// is typed as the struct the arm stands for (`aggregate_hook`'s
/// `None => return DECLINED` over a lent handle).
const EXIT_TYPED_PRODUCT: &str = "
copy struct Rec {
    a: u64,
    b: u64
}
fn first_sum(in xs: ChunkSeq[Rec]) -> u64 {
    let r = match xs.try_get(0) {
        Option::Some(r) => r,
        Option::None => return 7,
    };
    wrapping_add(r.a, r.b)
}
fn main() -> u64 {
    let mut xs: ChunkSeq[Rec] = ChunkSeq::new[Rec]();
    let empty = first_sum(in xs);
    xs.push(Rec { a: 3, b: 4 });
    wrapping_add(empty, first_sum(in xs))
}
";

/// Early returns typed as structs emitted from Vesper.
const MIN_EXIT_TYPED_PRODUCT_EMITTED: u64 = 6;

#[test]
fn vesper_exit_typed_as_struct_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(EXIT_TYPED_PRODUCT);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("exit_typed_product", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "exit_typed_product: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= MIN_EXIT_TYPED_PRODUCT_EMITTED,
            "only {emitted} struct-typed early return functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A `Fail::raise` whose `Never` result stands in a struct-typed `if`
/// (#2962, prism's `decoder_core_new`): one branch raises, the other
/// builds the struct, which holds sequences and is returned through the
/// result pointer.
const RAISE_PRODUCT: &str = "
copy enum Error {
    InvalidLimits,
    Other
}
copy struct Limits {
    head: u64,
    body: u64,
    most: u64
}
struct Head {
    method: ChunkSeq[u8],
    ends: ChunkSeq[u64],
    length: u64,
    close: bool
}
struct Core {
    limits: Limits,
    scan: u64,
    ended: bool,
    head: Head
}
fn empty_head() -> Head {
    Head { method: ChunkSeq::new[u8](), ends: ChunkSeq::new[u64](), length: 0, close: false }
}
fn core_new(limits: Limits) -> Core eff [Fail[Error]] {
    let sum = wrapping_add(limits.head, limits.body);
    if limits.head < 4 || sum < limits.head || sum > limits.most {
        Fail::raise(Error::InvalidLimits)
    } else {
        Core { limits: limits, scan: 0, ended: false, head: empty_head() }
    }
}
fn scan_of(limits: Limits) -> u64 eff [Fail[Error]] {
    let c = core_new(limits);
    wrapping_add(c.scan, c.head.length)
}
fn main() -> u64 {
    let good = handle Fail[Error] in {
        scan_of(Limits { head: 8, body: 8, most: 64 })
    } with {
        return v => v,
        raise(_e, _) => 7,
    };
    let bad = handle Fail[Error] in {
        scan_of(Limits { head: 1, body: 8, most: 64 })
    } with {
        return v => v,
        raise(_e, _) => 7,
    };
    wrapping_add(good, bad)
}
";

/// A handled body that makes and matches small enums kept as words (an
/// `Option` from a call), as an inlined callee leaves in the body.
const HANDLED_KEPT_ENUMS: &str = "
copy enum Bad {
    Zero,
    Odd(u64)
}
fn half(x: u64) -> Option[u64] {
    if x == 0 {
        Option::None
    } else {
        Option::Some(x / 2)
    }
}
fn quarter(x: u64) -> u64 eff [Fail[Bad]] {
    let h = match half(x) {
        Option::Some(h) => h,
        Option::None => Fail::raise(Bad::Zero),
    };
    match half(h) {
        Option::Some(q) => q,
        Option::None => Fail::raise(Bad::Odd(h)),
    }
}
fn steps(x: u64) -> u64 {
    handle Fail[Bad] in {
        let a = match half(x) {
            Option::Some(v) => v,
            Option::None => 0,
        };
        let b = match half(a) {
            Option::Some(v) => v,
            Option::None => 1,
        };
        wrapping_add(quarter(x), wrapping_add(a, b))
    } with {
        return v => v,
        raise(_e, _) => 77,
    }
}
fn main() -> u64 {
    wrapping_add(steps(0), wrapping_add(steps(1), steps(40)))
}
";

/// The handled bodies' functions at both optimizer settings.
const MIN_HANDLED_KEPT_ENUMS_EMITTED: u64 = 4;

#[test]
fn vesper_handled_kept_enums_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(HANDLED_KEPT_ENUMS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("handled_kept_enums", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "handled_kept_enums: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_HANDLED_KEPT_ENUMS_EMITTED / 2
        } else {
            MIN_HANDLED_KEPT_ENUMS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} handled-body functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Temporary sequences whose elements are plain data that is not a
/// register scalar (a struct, an enum): dropped after their last use by
/// releasing the header alone.
const PLAIN_ELEMENT_TEMPS: &str = "
copy struct Cell {
    lo: u64,
    hi: u8
}
copy enum Tag {
    Plain,
    Wide(u32)
}
fn cells(n: u64) -> ChunkSeq[Cell] {
    // Recursive, so the optimizer keeps the calls to it.
    if n > 1000 {
        return cells(wrapping_sub(n, 1000));
    }
    let mut s: ChunkSeq[Cell] = ChunkSeq::new[Cell]();
    s.push(Cell { lo: n, hi: 1 });
    s.push(Cell { lo: wrapping_add(n, 1), hi: 2 });
    s
}
fn tags(n: u64) -> ChunkSeq[Tag] {
    if n > 1000 {
        return tags(wrapping_sub(n, 1000));
    }
    let mut s: ChunkSeq[Tag] = ChunkSeq::new[Tag]();
    s.push(Tag::Plain);
    s.push(Tag::Wide(7));
    s
}
fn count_cells(in s: ChunkSeq[Cell]) -> u64 {
    s.len()
}
fn count_tags(in s: ChunkSeq[Tag]) -> u64 {
    s.len()
}
fn temp_cells(n: u64) -> u64 {
    count_cells(in cells(n))
}
fn temp_tags(n: u64) -> u64 {
    wrapping_add(count_tags(in tags(n)), count_tags(in tags(wrapping_add(n, 1))))
}
fn discarded_cells(n: u64) -> u64 {
    cells(n);
    wrapping_add(n, 1)
}
fn main() -> u64 {
    wrapping_add(wrapping_add(temp_cells(3), temp_tags(4)), discarded_cells(5))
}
";

/// The temporaries' functions at both optimizer settings.
const MIN_PLAIN_ELEMENT_TEMPS_EMITTED: u64 = 6;

#[test]
fn vesper_plain_element_temporaries_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(PLAIN_ELEMENT_TEMPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("plain_element_temps", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "plain_element_temps: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_PLAIN_ELEMENT_TEMPS_EMITTED / 2
        } else {
            MIN_PLAIN_ELEMENT_TEMPS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} plain-element temporary functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A call of a `Never` function that stands in a struct-typed match arm
/// (the eBPF decoder's `bad`): the callee returns a word, not result
/// storage, and the arm's value is that word.
const NEVER_CALL_PRODUCT: &str = "
copy enum DecodeError {
    InvalidOpcode { pc: u64, code: u8 },
    Reserved { pc: u64 }
}
copy struct Slot {
    code: u8,
    wide: u64
}
fn bad(pc: u64, code: u8) -> Never eff [Fail[DecodeError]] {
    Fail::raise(DecodeError::InvalidOpcode { pc: pc, code: code })
}
fn decode(pc: u64, code: u8) -> Slot eff [Fail[DecodeError]] {
    match code {
        1 => Slot { code: code, wide: 0 },
        2 => Slot { code: code, wide: pc },
        _ => bad(pc, code),
    }
}
copy enum Alu {
    Add,
    Neg,
    MovSx(u8)
}
fn alu_of(code: u8) -> Option[Alu] {
    if code == 1 {
        Option::Some(Alu::Add)
    } else if code == 2 {
        Option::Some(Alu::MovSx(code))
    } else {
        Option::None
    }
}
fn pick(pc: u64, code: u8) -> Alu eff [Fail[DecodeError]] {
    match alu_of(code) {
        Option::Some(o) => o,
        Option::None => if code < 9 {
            bad(pc, code)
        } else {
            bad(pc, 1)
        },
    }
}
fn main() -> u64 {
    0
}
";

/// `decode` and `pick` at both optimizer settings.
const MIN_NEVER_CALL_PRODUCT_EMITTED: u64 = 4;

#[test]
fn vesper_never_call_in_struct_results_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(NEVER_CALL_PRODUCT);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("never_call_product", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "never_call_product: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= MIN_NEVER_CALL_PRODUCT_EMITTED,
            "only {emitted} never-call functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `core_new` and `empty_head` at both optimizer settings.
const MIN_RAISE_PRODUCT_EMITTED: u64 = 4;

#[test]
fn vesper_raise_in_struct_results_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(RAISE_PRODUCT);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("raise_product", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "raise_product: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            emitted >= MIN_RAISE_PRODUCT_EMITTED,
            "only {emitted} raise-in-struct functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// The emissions from Vesper `INOUT_RESULTS` must reach over both builds:
/// 58, against 34 with none of these calls planned (before `bin_sum`'s
/// functions, which bring 54 without `ZEROED_CALL`). `use_all`,
/// `home_pair` and `home_quad` plan their result calls, `grow_on` and
/// `grow_local` lend their `ChunkSeq` locals, `eat_on` hands its scalars
/// on `sink`, and `wrap_bin`, `hold` and `bin_sum` call `make_bin`.
const MIN_INOUT_RESULT_CALLS_EMITTED: u64 = 58;

/// `push` on a `ChunkSeq` field of an `inout` struct (`self.body.push(n)`,
/// as the checks module's `Checks::fields` pushes, #2653), and on one of
/// a struct local (`c.out.push(x)`): the grown header is written back to
/// the field; and a `try_get` of a field of an `in` struct
/// (`a.hdr.try_get(i)`).
const FIELD_PUSH: &str = "
struct Acc {
    tag: u64,
    body: ChunkSeq[u64],
}

impl Acc {
    fn add(inout self, n: u64) {
        self.body.push(n);
        self.body.push(wrapping_add(n, self.tag));
    }
}

fn fill(inout acc: Acc, n: u64) {
    for i in 0..n {
        acc.add(i);
    }
}

fn local_push(n: u64) -> u64 {
    let mut c = Acc { tag: 1, body: ChunkSeq::new[u64]() };
    for i in 0..n {
        c.body.push(i);
    }
    c.body.len()
}

fn peek(in a: Acc, i: u64) -> u64 {
    match a.body.try_get(i) {
        Option::Some(v) => v,
        Option::None => 5,
    }
}

fn main() -> i64 {
    let mut acc = Acc { tag: 3, body: ChunkSeq::new[u64]() };
    fill(inout acc, 40);
    wrapping_i64(acc.body.len() ^ local_push(9) ^ peek(in acc, 2) ^ peek(in acc, 99))
}
";

#[test]
fn vesper_field_push_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FIELD_PUSH);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("field_push", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "field_push: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_FIELD_PUSH_EMITTED / 2
        } else {
            MIN_FIELD_PUSH_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} field-push functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `FIELD_PUSH`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_FIELD_PUSH_EMITTED: u64 = 4;

/// `extend` on a `ChunkSeq` field (`j.msg.extend(in m.as_slice())`, as
/// loom_calculus's JSON writer does, #2653): of an `inout` struct, of a
/// struct local, from a sequence and from a slice; the grown header is
/// written back to the field; and `extend` of struct and enum elements
/// with nothing to drop (aura's `out.extend(in p.ops.as_slice())`).
const FIELD_EXTEND: &str = "
struct Json {
    tag: u64,
    r#out: ChunkSeq[u8],
    msg: ChunkSeq[u8],
}

fn note(inout j: Json, in m: ChunkSeq[u8]) {
    j.msg.extend(in m.as_slice());
}

fn copy(inout j: Json, in s: Slice[u8]) {
    j.r#out.extend(in s);
    j.r#out.extend(in s);
}

fn local_extend(n: u64) -> u64 {
    let mut j = Json { tag: 1, r#out: ChunkSeq::new[u8](), msg: ChunkSeq::new[u8]() };
    let mut m: ChunkSeq[u8] = ChunkSeq::new[u8]();
    m.push(7);
    m.push(9);
    for _ in 0..n {
        j.r#out.extend(in m.as_slice());
        j.msg.extend(in m[0..1]);
    }
    wrapping_add(j.r#out.len(), j.msg.len())
}

copy struct Pair {
    a: u64,
    b: u32,
}

struct Batch {
    tag: u64,
    pairs: ChunkSeq[Pair],
}

copy enum Step {
    Go(u64),
    Stop,
}

fn batch_pairs(in p: Batch) -> ChunkSeq[Pair] {
    let mut r#out: ChunkSeq[Pair] = ChunkSeq::with_capacity[Pair](p.pairs.len());
    r#out.extend(in p.pairs.as_slice());
    r#out
}

fn steps_twice(in s: Slice[Step]) -> u64 {
    let mut v: ChunkSeq[Step] = ChunkSeq::new[Step]();
    v.extend(in s);
    v.extend(in s);
    v.len()
}

fn main() -> i64 {
    let mut j = Json { tag: 3, r#out: ChunkSeq::new[u8](), msg: ChunkSeq::new[u8]() };
    let mut m: ChunkSeq[u8] = ChunkSeq::new[u8]();
    for i in 0..30 {
        m.push(wrapping_u8(i));
    }
    for _ in 0..5 {
        note(inout j, in m);
        copy(inout j, in m.as_slice());
    }
    let mut b = Batch { tag: 2, pairs: ChunkSeq::new[Pair]() };
    let mut steps: ChunkSeq[Step] = ChunkSeq::new[Step]();
    for i in 0..4 {
        b.pairs.push(Pair { a: i, b: 7 });
        steps.push(if i == 2 { Step::Stop } else { Step::Go(i) });
    }
    let pairs = batch_pairs(in b);
    let mut sum: u64 = 0;
    for k in 0..pairs.len() {
        match pairs.try_get(k) {
            Option::Some(p) => sum = wrapping_add(sum, wrapping_add(p.a, widen_u64(p.b))),
            Option::None => {},
        }
    }
    let n = steps_twice(in steps.as_slice());
    wrapping_i64(j.r#out.len() ^ j.msg.len() ^ local_extend(20) ^ j.tag ^ sum ^ n ^ b.tag)
}
";

#[test]
fn vesper_field_extend_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FIELD_EXTEND);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("field_extend", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "field_extend: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_FIELD_EXTEND_EMITTED / 2
        } else {
            MIN_FIELD_EXTEND_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} field-extend functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `FIELD_EXTEND`'s functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_FIELD_EXTEND_EMITTED: u64 = 14;

/// Counted loops `bounds_hoist` guards (#2653): a bound that is not the
/// sequence's own length gets a `BoundsGuard` before the loop and
/// unchecked `Hoisted(Get)`, `Hoisted(Set)` and `Hoisted(TrySet)`
/// accesses in its fast copy, as resonance's `p_accumulate` and tensor's
/// `s_add_assign` do; over a slice lent `inout`, and over a `ChunkSeq`
/// read at an offset (a guard with a `plus` term).
const GUARDED_LOOPS: &str = "
fn acc_min(inout r#out: Slice[u32], in x: Slice[u32]) eff [Fail[RuntimeError]] {
    let mut n = r#out.len();
    if x.len() < n {
        n = x.len();
    }
    for k in 0..n {
        let v = wrapping_add(r#out[k], x[k]);
        r#out.set(k, v);
    }
}

fn mark(inout r#out: Slice[u32], n: u64) -> u64 {
    let mut stored: u64 = 0;
    for k in 0..n {
        if r#out.try_set(k, 9) {
            stored = wrapping_add(stored, 1);
        }
    }
    stored
}

fn sum_next(in s: ChunkSeq[u64], n: u64) -> u64 eff [Fail[RuntimeError]] {
    let mut acc: u64 = 0;
    for k in 0..n {
        acc = wrapping_add(acc, s[wrapping_add(k, 1)]);
    }
    acc
}

fn run(inout a: ChunkSeq[u32], in c: ChunkSeq[u32], in w: ChunkSeq[u64]) -> u64 eff [Fail[RuntimeError]] {
    acc_min(inout a[0..a.len()], in c.as_slice());
    let marked = mark(inout a[0..a.len()], 50);
    wrapping_add(marked, wrapping_add(sum_next(in w, 30), sum_next(in w, 2)))
}

fn main() -> i64 {
    let mut a: ChunkSeq[u32] = ChunkSeq::new[u32]();
    let mut c: ChunkSeq[u32] = ChunkSeq::new[u32]();
    let mut w: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..40 {
        a.push(wrapping_u32(i));
        c.push(wrapping_u32(wrapping_mul(i, 3)));
        w.push(wrapping_mul(i, 7));
    }
    let r = handle Fail[RuntimeError] in {
        run(inout a, in c, in w)
    } with {
        return value => value,
        raise(error, resume) => 5,
    };
    wrapping_i64(widen_u64(a.try_get(3).unwrap_or(0)) ^ r)
}
";

#[test]
fn vesper_guarded_loops_match() {
    big_stack(|| {
        for made in [false, true] {
            MADE_POOLS.with(|m| m.set(made));
            let parsed = vesper::parser::parse(GUARDED_LOOPS);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let before = EMITTED_HERE.with(std::cell::Cell::get);
            let total = both("guarded_loops", &checked.world, true);
            let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
            eprintln!(
                "guarded_loops (made pools {made}): {}; {emitted} functions emitted from Vesper",
                total.summary()
            );
            let ran = if cross() { 0 } else { 2 };
            assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
            let min_emitted = if cross() {
                MIN_GUARDED_LOOPS_EMITTED / 2
            } else {
                MIN_GUARDED_LOOPS_EMITTED
            };
            assert!(
                emitted >= min_emitted,
                "only {emitted} guarded-loop functions came from Vesper (expected {min_emitted})"
            );
            assert!(total.is_clean(), "{}", total.summary());
        }
        MADE_POOLS.with(|m| m.set(false));
    });
}

/// `GUARDED_LOOPS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_GUARDED_LOOPS_EMITTED: u64 = 14;

/// `pop` on a `ChunkSeq` whose `Option` is matched at once (forge's
/// delimiter stack, #2653); `clear` of a `ChunkSeq` of copy structs, of a
/// field (serde's `doc.tokens.clear()`) and of a local; and `push` of copy
/// struct and enum elements (connection's `plan.push(Action::Abandon {
/// .. })`).
const POP_CLEAR: &str = "
copy struct Tok {
    start: u64,
    end: u64,
}

struct Doc {
    tokens: ChunkSeq[Tok],
    work: u64,
}

fn unwind(inout stack: ChunkSeq[u64], n: u64) -> u64 {
    let mut acc: u64 = 0;
    for _ in 0..n {
        let top = match stack.pop() {
            Option::Some(x) => x,
            Option::None => 7,
        };
        acc = wrapping_add(wrapping_mul(acc, 3), top);
    }
    acc
}

fn reset(inout doc: Doc) -> u64 {
    let before = doc.tokens.len();
    doc.tokens.clear();
    wrapping_add(before, doc.tokens.len())
}

fn reset_local(n: u64) -> u64 {
    let mut toks: ChunkSeq[Tok] = ChunkSeq::new[Tok]();
    for i in 0..n {
        toks.push(Tok { start: i, end: wrapping_add(i, 1) });
    }
    toks.clear();
    toks.len()
}

copy enum Action {
    Abandon {
        sequence: u64
    },
    Discard {
        sequence: u64,
        id: bool
    },
}

fn plan_close(inout plan: ChunkSeq[Action], n: u64) {
    for i in 0..n {
        if i % 2 == 0 {
            plan.push(Action::Abandon { sequence: i });
        } else {
            plan.push(Action::Discard { sequence: i, id: true });
        }
    }
}

fn main() -> i64 {
    let mut plan: ChunkSeq[Action] = ChunkSeq::new[Action]();
    plan_close(inout plan, 11);
    let mut stack: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..9 {
        stack.push(wrapping_mul(i, 5));
    }
    let a = unwind(inout stack, 12);
    let mut doc = Doc { tokens: ChunkSeq::new[Tok](), work: 0 };
    doc.tokens.push(Tok { start: 1, end: 2 });
    let r = reset(inout doc);
    wrapping_i64(a ^ r ^ reset_local(5) ^ stack.len() ^ plan.len())
}
";

#[test]
fn vesper_pop_clear_match() {
    big_stack(|| {
        for made in [false, true] {
            MADE_POOLS.with(|m| m.set(made));
            let parsed = vesper::parser::parse(POP_CLEAR);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let before = EMITTED_HERE.with(std::cell::Cell::get);
            let total = both("pop_clear", &checked.world, true);
            let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
            eprintln!(
                "pop_clear (made pools {made}): {}; {emitted} functions emitted from Vesper",
                total.summary()
            );
            let ran = if cross() { 0 } else { 2 };
            assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
            let min_emitted = if cross() {
                MIN_POP_CLEAR_EMITTED / 2
            } else {
                MIN_POP_CLEAR_EMITTED
            };
            assert!(
                emitted >= min_emitted,
                "only {emitted} pop/clear functions came from Vesper (expected {min_emitted})"
            );
            assert!(total.is_clean(), "{}", total.summary());
        }
        MADE_POOLS.with(|m| m.set(false));
    });
}

/// `POP_CLEAR`'s functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_POP_CLEAR_EMITTED: u64 = 12;

/// `push_str` of a `Str` onto a `String` (#2653): kit's `greet`, a string
/// built from `String::with_capacity`, a literal and a parameter, and
/// `push_str` on a `String` lent `inout` that grows past its capacity.
const PUSH_STR: &str = "
fn greet(in name: Str) -> String {
    let mut s = String::with_capacity(8);
    s.push_str(\"hello, \");
    s.push_str(name);
    s
}

fn shout(inout s: String, in tail: Str) {
    s.push_str(tail);
    s.push_str(\"!\");
}

fn main() -> i64 {
    let mut g = greet(in \"vesper\");
    for _ in 0..40 {
        shout(inout g, in \"abc\");
    }
    wrapping_i64(g.len())
}
";

#[test]
fn vesper_push_str_matches() {
    big_stack(|| {
        for made in [false, true] {
            MADE_POOLS.with(|m| m.set(made));
            let parsed = vesper::parser::parse(PUSH_STR);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let before = EMITTED_HERE.with(std::cell::Cell::get);
            let total = both("push_str", &checked.world, true);
            let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
            eprintln!(
                "push_str (made pools {made}): {}; {emitted} functions emitted from Vesper",
                total.summary()
            );
            let ran = if cross() { 0 } else { 2 };
            assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
            let min_emitted = if cross() {
                MIN_PUSH_STR_EMITTED / 2
            } else {
                MIN_PUSH_STR_EMITTED
            };
            assert!(
                emitted >= min_emitted,
                "only {emitted} push_str functions came from Vesper (expected {min_emitted})"
            );
            assert!(total.is_clean(), "{}", total.summary());
        }
        MADE_POOLS.with(|m| m.set(false));
    });
}

/// `PUSH_STR`'s functions emitted from Vesper on this test's thread, both
/// settings, both comparisons of a JIT-running host.
const MIN_PUSH_STR_EMITTED: u64 = 8;

/// `push_char` onto a `String` (#3407, `String::from_utf8`): scalars of
/// every encoded width, a surrogate and a value past the last scalar
/// (neither appended), onto a local and onto a `String` lent `inout`.
const PUSH_CHAR: &str = "
fn add(inout s: String, c: u32) {
    s.push_char(c);
}

fn build(n: u64) -> u64 {
    let mut s = String::with_capacity(2);
    for i in 0..n {
        s.push_char(65);
        s.push_char(233);
        s.push_char(8364);
        s.push_char(128512);
        s.push_char(55296);
        s.push_char(1114112);
    }
    s.len()
}

fn main() -> i64 {
    let mut g = String::new();
    for i in 0..9 {
        add(inout g, 97);
        add(inout g, 955);
    }
    wrapping_i64(g.len() ^ build(5))
}
";

#[test]
fn vesper_push_char_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(PUSH_CHAR);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("push_char", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "push_char: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_PUSH_CHAR_EMITTED / 2
        } else {
            MIN_PUSH_CHAR_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} push_char functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `PUSH_CHAR`'s functions emitted from Vesper on this test's thread, both
/// settings, both comparisons of a JIT-running host.
const MIN_PUSH_CHAR_EMITTED: u64 = 4;

/// `try_set` of a struct element with nothing to drop (#3407, ignis's
/// `assemble`): into a `ChunkSeq` lent `inout` and a local, in
/// and past bounds.
const TRY_SET_STRUCTS: &str = "
struct Cell {
    a: u64,
    b: u64,
}

fn put(inout s: ChunkSeq[Cell], at: u64, a: u64) -> bool {
    s.try_set(at, Cell { a: a, b: 7 })
}

fn stamp(inout s: ChunkSeq[Cell], from: u64, to: u64) {
    for i in from..to {
        let c = Cell { a: i, b: 5 };
        s.try_set(i, sink c);
    }
}

fn local(n: u64) -> u64 {
    let mut s: ChunkSeq[Cell] = ChunkSeq::new[Cell]();
    for i in 0..n {
        s.push(Cell { a: i, b: 1 });
    }
    let mut hits: u64 = 0;
    for i in 0..wrapping_add(n, 2) {
        let c = Cell { a: wrapping_add(i, 100), b: 2 };
        if s.try_set(i, sink c) {
            hits = wrapping_add(hits, 1);
        }
    }
    hits
}

fn main() -> i64 {
    let mut s: ChunkSeq[Cell] = ChunkSeq::new[Cell]();
    s.push(Cell { a: 1, b: 2 });
    s.push(Cell { a: 3, b: 4 });
    let mut hits: u64 = local(4);
    stamp(inout s, 0, 4);
    if put(inout s, 1, 5) {
        hits = wrapping_add(hits, 1);
    }
    if put(inout s, 2, 6) {
        hits = wrapping_add(hits, 10);
    }
    if put(inout s, 0, 8) {
        hits = wrapping_add(hits, 100);
    }
    wrapping_i64(hits)
}
";

#[test]
fn vesper_try_set_structs_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(TRY_SET_STRUCTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("try_set_structs", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "try_set_structs: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_TRY_SET_STRUCTS_EMITTED / 2
        } else {
            MIN_TRY_SET_STRUCTS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} struct try_set functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `TRY_SET_STRUCTS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_TRY_SET_STRUCTS_EMITTED: u64 = 5;

/// `try_set` and `set` of a float element into a slice lent `inout` and a
/// `ChunkSeq` (kinetic's `diff_detect_contacts` writes `Slice[f64]`
/// sweeps), in and past bounds.
const FLOAT_STORES: &str = "
fn put(inout s: Slice[f64], at: u64, x: f64) -> bool {
    s.try_set(at, x)
}

fn put_checked(inout s: Slice[f64], at: u64, x: f64) eff [Fail[RuntimeError]] {
    s.set(at, x);
}

fn fill_sweep(inout s: Slice[f64], n: u64) -> u64 {
    let mut hits: u64 = 0;
    for i in 0..n {
        if s.try_set(i, 0.5) {
            hits = wrapping_add(hits, 1);
        }
    }
    hits
}

fn local(n: u64) -> u64 {
    let mut s: ChunkSeq[f64] = ChunkSeq::new[f64]();
    for i in 0..n {
        s.push(1.5);
    }
    let mut hits: u64 = 0;
    for i in 0..wrapping_add(n, 2) {
        if s.try_set(i, 2.5) {
            hits = wrapping_add(hits, 1);
        }
    }
    hits
}

fn main() -> i64 {
    let mut s: ChunkSeq[f64] = ChunkSeq::new[f64]();
    s.push(1.0);
    s.push(2.0);
    s.push(3.0);
    let mut hits: u64 = local(4);
    hits = wrapping_add(hits, fill_sweep(inout s.as_slice(), 5));
    if put(inout s.as_slice(), 1, 4.0) {
        hits = wrapping_add(hits, 10);
    }
    if put(inout s.as_slice(), 7, 4.0) {
        hits = wrapping_add(hits, 100);
    }
    handle Fail[RuntimeError] in {
        put_checked(inout s.as_slice(), 2, 6.0);
    } with {
        return v => (),
        raise(e, k) => (),
    };
    wrapping_i64(hits)
}
";

#[test]
fn vesper_float_stores_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FLOAT_STORES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("float_stores", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "float_stores: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_FLOAT_STORES_EMITTED / 2
        } else {
            MIN_FLOAT_STORES_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} float store functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `FLOAT_STORES`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_FLOAT_STORES_EMITTED: u64 = 12;

/// `swap` of two `ChunkSeq` places (ebpf's `interp_run`, forge's
/// `fg_resolve`): a local with a field of a struct lent `inout`, and two
/// locals.
const SEQ_SWAPS: &str = "
struct Mach {
    words: ChunkSeq[u64],
    bytes: ChunkSeq[u8],
}

fn exchange(inout m: Mach) -> u64 {
    let mut w: ChunkSeq[u64] = ChunkSeq::new[u64]();
    let mut bytes: ChunkSeq[u8] = ChunkSeq::new[u8]();
    w.push(7);
    bytes.push(1);
    bytes.push(2);
    swap(inout w, inout m.words);
    swap(inout bytes, inout m.bytes);
    wrapping_add(w.len(), bytes.len())
}

struct St {
    a: u64,
    b: u64,
    v: ChunkSeq[u64],
}

struct Rec {
    st: St,
    stage: St,
}

fn flip(inout rec: Rec) -> u64 {
    swap(inout rec.st, inout rec.stage);
    wrapping_add(rec.st.a, rec.stage.a)
}

fn flip_local(n: u64) -> u64 {
    let mut x = St { a: n, b: 2, v: ChunkSeq::new[u64]() };
    let mut y = St { a: 7, b: 8, v: ChunkSeq::new[u64]() };
    x.v.push(1);
    swap(inout x, inout y);
    wrapping_add(wrapping_add(x.a, y.a), x.v.len())
}

fn pair(n: u64) -> u64 {
    let mut a: ChunkSeq[u64] = ChunkSeq::new[u64]();
    let mut b: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..n {
        a.push(i);
    }
    b.push(1);
    swap(inout a, inout b);
    wrapping_add(wrapping_mul(a.len(), 10), b.len())
}

fn take_field(inout m: Mach) -> u64 {
    let old = replace(inout m.bytes, ChunkSeq::new[u8]());
    old.len()
}

fn take_local(n: u64) -> u64 {
    let mut a: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..n {
        a.push(i);
    }
    let old = replace(inout a, ChunkSeq::new[u64]());
    wrapping_add(wrapping_mul(old.len(), 10), a.len())
}

fn main() -> i64 {
    let mut m = Mach { words: ChunkSeq::new[u64](), bytes: ChunkSeq::new[u8]() };
    m.words.push(1);
    m.words.push(2);
    m.words.push(3);
    let r = wrapping_add(exchange(inout m), wrapping_add(take_field(inout m), take_local(5)));
    let mut rec = Rec { st: St { a: 1, b: 2, v: ChunkSeq::new[u64]() }, stage: St { a: 10, b: 20, v: ChunkSeq::new[u64]() } };
    let fl = wrapping_add(flip(inout rec), flip_local(3));
    wrapping_i64(wrapping_add(fl, wrapping_add(r, wrapping_add(pair(4), m.words.len()))))
}
";

#[test]
fn vesper_seq_swaps_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SEQ_SWAPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("seq_swaps", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "seq_swaps: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_SEQ_SWAPS_EMITTED / 2
        } else {
            MIN_SEQ_SWAPS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} swap functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `SEQ_SWAPS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_SEQ_SWAPS_EMITTED: u64 = 12;

/// `replace(inout slot, ..)` of an element view (`FlatTable::insert`'s
/// `match self.vals.try_get_mut(e)`): the bind names the eight-byte element
/// in place, the `replace` writes it, and a later read sees the new word.
const VIEW_REPLACES: &str = "
fn put(inout vals: ChunkSeq[u64], e: u64, sink v: u64) -> Option[u64] {
    return match vals.try_get_mut(e) {
        Option::Some(slot) => Option::Some(replace(inout slot, sink v)),
        Option::None => Option::None,
    };
}

fn put_read(inout vals: ChunkSeq[u64], e: u64) -> u64 {
    return match vals.try_get_mut(e) {
        Option::Some(slot) => {
            let old = replace(inout slot, 7);
            wrapping_add(old, slot)
        }
        Option::None => 0,
    };
}

fn put_byte(inout vals: ChunkSeq[u8], e: u64, sink v: u8) -> Option[u8] {
    return match vals.try_get_mut(e) {
        Option::Some(slot) => Option::Some(replace(inout slot, sink v)),
        Option::None => Option::None,
    };
}

fn put_quarter(inout vals: ChunkSeq[u32], e: u64, sink v: u32) -> u64 {
    return match vals.try_get_mut(e) {
        Option::Some(slot) => {
            let old = replace(inout slot, v);
            wrapping_add(widen_u64(old), widen_u64(slot))
        }
        Option::None => 0,
    };
}

fn main() -> i64 {
    let mut bytes: ChunkSeq[u8] = ChunkSeq::new[u8]();
    bytes.push(3);
    bytes.push(4);
    let mut quarters: ChunkSeq[u32] = ChunkSeq::new[u32]();
    quarters.push(5);
    let nb = match put_byte(inout bytes, 1, 200) {
        Option::Some(old) => widen_u64(old),
        Option::None => 100,
    };
    let nq = put_quarter(inout quarters, 0, 70000);
    let mut vals: ChunkSeq[u64] = ChunkSeq::new[u64]();
    vals.push(1);
    vals.push(2);
    let a = match put(inout vals, 1, 9) {
        Option::Some(old) => old,
        Option::None => 100,
    };
    let b = match put(inout vals, 5, 9) {
        Option::Some(old) => old,
        Option::None => 100,
    };
    wrapping_i64(wrapping_add(wrapping_add(nb, nq), wrapping_add(wrapping_add(a, b), wrapping_add(put_read(inout vals, 0), vals.len()))))
}
";

#[test]
fn vesper_view_replaces_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(VIEW_REPLACES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        assert!(
            !checked.world.element_views.is_empty(),
            "the fixture names no element view"
        );
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("view_replaces", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "view_replaces: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let min_emitted = if cross() {
            MIN_VIEW_REPLACES_EMITTED / 2
        } else {
            MIN_VIEW_REPLACES_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} view functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `VIEW_REPLACES`' `put` and `put_read` emitted from Vesper, both settings.
const MIN_VIEW_REPLACES_EMITTED: u64 = 6;

/// `extend_ascii_lowercase` into a byte `ChunkSeq` that is lent `inout`, a
/// local and a struct's field (response's `response_plan_header`), from a
/// slice and a `ChunkSeq`, with and without room.
const EXTEND_LOWERS: &str = "
struct Head {
    name: ChunkSeq[u8],
}

fn lower_into(inout s: ChunkSeq[u8], in src: Slice[u8]) -> u64 {
    s.extend_ascii_lowercase(in src);
    s.len()
}

fn lower_field(inout h: Head, in src: Slice[u8]) -> u64 {
    h.name.extend_ascii_lowercase(in src);
    h.name.len()
}

fn lower_local(in src: Slice[u8], n: u64) -> u64 {
    let mut s: ChunkSeq[u8] = ChunkSeq::new[u8]();
    for i in 0..n {
        s.push(65);
    }
    s.extend_ascii_lowercase(in src);
    s.len()
}

fn main() -> i64 {
    let mut src: ChunkSeq[u8] = ChunkSeq::new[u8]();
    src.push(72);
    src.push(105);
    src.push(90);
    let mut s: ChunkSeq[u8] = ChunkSeq::new[u8]();
    let mut h = Head { name: ChunkSeq::new[u8]() };
    let a = lower_into(inout s, in src.as_slice());
    let b = lower_field(inout h, in src.as_slice());
    let c = lower_local(in src.as_slice(), 20);
    wrapping_i64(wrapping_add(a, wrapping_add(b, c)))
}
";

#[test]
fn vesper_extend_lowers_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(EXTEND_LOWERS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("extend_lowers", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "extend_lowers: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_EXTEND_LOWERS_EMITTED / 2
        } else {
            MIN_EXTEND_LOWERS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} lowercase extend functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `EXTEND_LOWERS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_EXTEND_LOWERS_EMITTED: u64 = 4;

/// `String::clear` of an `inout` string, a local and a struct's field
/// (kit's `note_clear`), with and without content.
const STR_CLEARS: &str = "
struct Note {
    text: String,
}

fn clear_into(inout s: String) -> u64 {
    s.clear();
    s.len()
}

fn clear_field(inout n: Note) -> u64 {
    n.text.clear();
    n.text.len()
}

fn clear_local(in tail: Str) -> u64 {
    let mut s = String::with_capacity(8);
    s.push_str(tail);
    s.clear();
    s.push_str(\"b\");
    s.len()
}

fn main() -> i64 {
    let mut s = String::with_capacity(8);
    s.push_str(\"xy\");
    let mut n = Note { text: String::with_capacity(8) };
    n.text.push_str(\"zw\");
    let a = clear_into(inout s);
    let b = clear_field(inout n);
    let c = clear_local(in \"hello\");
    wrapping_i64(wrapping_add(a, wrapping_add(b, c)))
}
";

#[test]
fn vesper_str_clears_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(STR_CLEARS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("str_clears", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "str_clears: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_STR_CLEARS_EMITTED / 2
        } else {
            MIN_STR_CLEARS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} string clear functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `STR_CLEARS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_STR_CLEARS_EMITTED: u64 = 4;

/// An array indexed through a value the walk holds as a pointer, not a
/// place (kinetic's `aba`): a call's array result (`axis[0]`), a local
/// array read for several elements, and a row of a nested array (`e[r][c]`).
const ARRAY_COPY_BASES: &str = "
fn get3(in v: [f64; 6], at: u64) -> [f64; 3] {
    [v[at % 6], v[0], v[at % 5]]
}

fn from_call(in v: [f64; 6], at: u64) -> f64 {
    let axis = get3(in v, at);
    axis[0] * axis[1] + axis[2]
}

fn call_direct(in v: [f64; 6]) -> f64 {
    get3(in v, 7)[1]
}

fn nested(c: f64) -> f64 {
    let e: [[f64; 3]; 3] = [[1.0, 0.0, c], [0.0, 1.0, 0.0], [c, 0.0, 1.0]];
    let mut s: f64 = 0.0;
    for r in 0..3 {
        for k in 0..3 {
            s = s + e[r][k] * c;
        }
    }
    s
}

fn main() -> i64 {
    let v: [f64; 6] = [1.5, 2.5, 3.5, 4.5, 5.5, 6.5];
    let a = from_call(in v, 1);
    let b = call_direct(in v);
    let c = nested(2.0);
    wrapping_i64(0)
}
";

#[test]
fn vesper_array_copy_bases_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(ARRAY_COPY_BASES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("array_copy_bases", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "array_copy_bases: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_ARRAY_COPY_BASES_EMITTED / 2
        } else {
            MIN_ARRAY_COPY_BASES_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} array copy-base functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `ARRAY_COPY_BASES`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_ARRAY_COPY_BASES_EMITTED: u64 = 14;

/// A `ChunkSeq` handed on `sink` to a plain call, a struct holding it
/// returned from a call over two slice views (kinetic's `big_add` over
/// `signed_add` and `make`).
const SINK_SEQS: &str = "
struct Big {
    neg: bool,
    mag: ChunkSeq[u64],
}

fn nat_len(in a: Slice[u64]) -> u64 {
    a.len()
}

fn nat_sum(in a: Slice[u64], in b: Slice[u64]) -> ChunkSeq[u64] {
    let n = nat_len(in a);
    let mut r: ChunkSeq[u64] = ChunkSeq::with_capacity[u64](wrapping_add(n, 1));
    for i in 0..n {
        r.push(wrapping_add(i, 7));
    }
    r
}

fn make(neg: bool, sink mag: ChunkSeq[u64]) -> Big {
    let z = nat_len(in mag.as_slice()) == 0;
    Big { neg: neg && !z, mag: mag }
}

fn signed_add(an: bool, in a: Slice[u64], bn: bool, in b: Slice[u64]) -> Big {
    if an == bn {
        return make(an, nat_sum(in a, in b));
    }
    make(bn, nat_sum(in b, in a))
}

fn big_add(in a: Big, in b: Big) -> Big {
    signed_add(a.neg, in a.mag.as_slice(), b.neg, in b.mag.as_slice())
}

fn main() -> i64 {
    let mut m: ChunkSeq[u64] = ChunkSeq::new[u64]();
    m.push(1);
    let x = Big { neg: false, mag: m };
    let mut m2: ChunkSeq[u64] = ChunkSeq::new[u64]();
    m2.push(2);
    let y = Big { neg: true, mag: m2 };
    let z = big_add(in x, in y);
    wrapping_i64(z.mag.len())
}
";

#[test]
fn vesper_sink_seqs_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SINK_SEQS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("sink_seqs", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "sink_seqs: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_SINK_SEQS_EMITTED / 2
        } else {
            MIN_SINK_SEQS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} sink-seq functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `SINK_SEQS`' functions emitted from Vesper on this test's thread, both
/// settings, both comparisons of a JIT-running host.
const MIN_SINK_SEQS_EMITTED: u64 = 18;

/// `Get` of a `ChunkSeq` element that is a struct: an `Atomic[bool]` cell
/// read for its receiver (the port pilot's `mark_load`) and a plain struct
/// copied out. The Rust walk copies the element to fresh storage.
const STRUCT_GETS: &str = "
copy struct Pt {
    a: u64,
    b: u64,
}

struct Ring {
    marks: ChunkSeq[Atomic[bool]],
    slots: ChunkSeq[Atomic[u64]],
    mask: u64,
}

fn mark_load(in r: Ring, i: u64) -> bool eff [Fail[RuntimeError]] {
    r.marks[i & r.mask].load(MemoryOrder::SeqCst)
}

fn slot_load(in r: Ring, i: u64) -> u64 eff [Fail[RuntimeError]] {
    r.slots[i & r.mask].load(MemoryOrder::Acquire)
}

fn pt_sum(in v: ChunkSeq[Pt], i: u64) -> u64 eff [Fail[RuntimeError]] {
    let p = v[i];
    wrapping_add(p.a, p.b)
}

fn main() -> i64 {
    let mut v: ChunkSeq[Pt] = ChunkSeq::new[Pt]();
    v.push(Pt { a: 1, b: 2 });
    v.push(Pt { a: 3, b: 4 });
    let mut marks: ChunkSeq[Atomic[bool]] = ChunkSeq::new[Atomic[bool]]();
    let mut slots: ChunkSeq[Atomic[u64]] = ChunkSeq::new[Atomic[u64]]();
    for i in 0..4 {
        let m: Atomic[bool] = Atomic::new(true);
        marks.push(sink m);
        let c: Atomic[u64] = Atomic::new(wrapping_u64(i));
        slots.push(sink c);
    }
    let r = Ring { marks: marks, slots: slots, mask: 3 };
    let s = handle Fail[RuntimeError] in {
        let a = pt_sum(in v, 1);
        let b = if mark_load(in r, 2) { 1 } else { 0 };
        wrapping_add(a, wrapping_add(b, slot_load(in r, 5)))
    } with {
        return x => x,
        raise(e, k) => 0
    };
    wrapping_i64(s)
}
";

#[test]
fn vesper_struct_gets_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(STRUCT_GETS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("struct_gets", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("struct_gets: {}; emitted {names:?}", total.summary());
        for f in ["mark_load", "slot_load", "pt_sum"] {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `pop` of a `ChunkSeq` whose `Option` result is dropped or kept in
/// memory (lean_syntax's `truncate_scope`), through a field of a struct
/// lent `inout`, and of struct elements.
const POPS: &str = "
struct R {
    scope: ChunkSeq[u64],
    all: bool,
}

struct Pair {
    a: u64,
    b: u64,
}

fn truncate_scope(inout r: R, depth: u64) {
    loop {
        if r.scope.len() <= depth {
            break;
        }
        let x = r.scope.pop();
    }
}

fn top(inout s: ChunkSeq[u64]) -> u64 {
    match s.pop() {
        Option::Some(v) => v,
        Option::None => 0,
    }
}

fn room(inout s: ChunkSeq[Pair], n: u64) -> u64 {
    s.reserve(n);
    s.len()
}

fn top_pair(inout s: ChunkSeq[Pair]) -> u64 {
    match s.pop() {
        Option::Some(p) => wrapping_add(p.a, p.b),
        Option::None => 0,
    }
}

fn main() -> i64 {
    let mut r = R { scope: ChunkSeq::new[u64](), all: false };
    r.scope.push(1);
    r.scope.push(2);
    r.scope.push(3);
    truncate_scope(inout r, 1);
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(5);
    let mut ps: ChunkSeq[Pair] = ChunkSeq::new[Pair]();
    ps.push(Pair { a: 1, b: 2 });
    let rm = room(inout ps, 40);
    let t = wrapping_add(top(inout s), top(inout s));
    wrapping_i64(wrapping_add(wrapping_add(t, rm), wrapping_add(top_pair(inout ps), wrapping_add(top_pair(inout ps), r.scope.len()))))
}
";

#[test]
fn vesper_pops_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(POPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("pops", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "pops: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `copy_from` and `try_copy_from` (#2653): resonance's `p_copy` (into a
/// slice lent `inout`, raising `IndexOutOfBounds` when it does not fit),
/// aegis's `sig_structure` (`try_copy_from` of a literal's bytes and of a
/// parameter, its fit unused), a sub-slice source, and a `ChunkSeq`
/// receiver.
const COPY_FROM: &str = "
fn p_copy(inout r#out: Slice[u32], in src: Slice[u32]) eff [Fail[RuntimeError]] {
    r#out.copy_from(0, in src);
}

fn write_bstr(inout r#out: Slice[u8], at: u64, in data: Slice[u8]) -> u64 {
    r#out.try_copy_from(at, in data);
    wrapping_add(at, data.len())
}

fn sig(in pay: Slice[u8], inout r#out: Slice[u8]) -> u64 {
    let context = \"Signature1\".as_bytes();
    r#out.try_copy_from(2, in context);
    let p = wrapping_add(2, context.len());
    write_bstr(inout r#out, p, in pay)
}

fn fits(inout r#out: Slice[u8], in b: Slice[u8], off: u64, len: u64) -> bool {
    r#out.try_copy_from(1, in b[off..wrapping_add(off, len)])
}

fn framed(in body: Slice[u8]) -> u64 eff [Fail[RuntimeError]] {
    let mut buf: ChunkSeq[u8] = ChunkSeq::new[u8]();
    buf.resize(wrapping_add(body.len(), 4), 0);
    buf.copy_from(4, in body);
    buf.len()
}

fn copies() -> u64 eff [Fail[RuntimeError]] {
    let mut r#out: ChunkSeq[u32] = ChunkSeq::new[u32]();
    r#out.resize(6, 1);
    let mut src: ChunkSeq[u32] = ChunkSeq::new[u32]();
    src.push(5);
    src.push(7);
    p_copy(inout r#out.as_slice_mut(), in src.as_slice());
    let mut bytes: ChunkSeq[u8] = ChunkSeq::new[u8]();
    bytes.resize(40, 0);
    let n = sig(in \"payload\".as_bytes(), inout bytes.as_slice_mut());
    let ok = fits(inout bytes.as_slice_mut(), in \"abcdef\".as_bytes(), 1, 3);
    let no = fits(inout bytes.as_slice_mut(), in \"abcdef\".as_bytes(), 2, 60);
    let f = framed(in \"xyz\".as_bytes());
    let mut t: u64 = 0;
    if ok {
        t = wrapping_add(t, 1);
    }
    if no {
        t = wrapping_add(t, 2);
    }
    wrapping_add(wrapping_add(n, f), wrapping_add(t, r#out.len()))
}

fn main() -> i64 {
    let s = handle Fail[RuntimeError] in { copies() } with { return v => v, raise(e, k) => 4141, };
    wrapping_i64(s)
}
";

#[test]
fn vesper_copy_from_matches() {
    big_stack(|| {
        for made in [false, true] {
            MADE_POOLS.with(|m| m.set(made));
            let parsed = vesper::parser::parse(COPY_FROM);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let before = EMITTED_HERE.with(std::cell::Cell::get);
            let total = both("copy_from", &checked.world, true);
            let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
            eprintln!(
                "copy_from (made pools {made}): {}; {emitted} functions emitted from Vesper",
                total.summary()
            );
            let ran = if cross() { 0 } else { 2 };
            assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
            let min_emitted = if cross() {
                MIN_COPY_FROM_EMITTED / 2
            } else {
                MIN_COPY_FROM_EMITTED
            };
            assert!(
                emitted >= min_emitted,
                "only {emitted} copy_from functions came from Vesper (expected {min_emitted})"
            );
            assert!(total.is_clean(), "{}", total.summary());
        }
        MADE_POOLS.with(|m| m.set(false));
    });
}

/// `COPY_FROM`'s functions emitted from Vesper on this test's thread, both
/// settings, both comparisons of a JIT-running host.
const MIN_COPY_FROM_EMITTED: u64 = 16;

/// `copy_within` and `try_copy_within` (#2653): h3's `drain_front`
/// (`try_copy_within` on a `ChunkSeq` lent `inout`, its fit unused),
/// warp's header shift (overlapping, toward the front), a move toward the
/// back over an overlap, a slice lent `inout` raising `IndexOutOfBounds`
/// when the interval does not fit, and a field receiver.
const COPY_WITHIN: &str = "
copy struct Pkt {
    data: ChunkSeq[u8],
    n: u64,
}

fn drain_front(inout s: ChunkSeq[u32], from: u64) {
    let n = s.len();
    let _m = s.try_copy_within(from, n, 0);
    s.truncate(wrapping_sub(n, from));
}

fn shift(inout r#out: Slice[u8], lo: u64, hi: u64, at: u64) eff [Fail[RuntimeError]] {
    r#out.copy_within(lo, hi, at);
}

fn back(inout p: Pkt, k: u64) -> bool {
    let n = p.data.len();
    p.data.try_copy_within(0, wrapping_sub(n, k), k)
}

fn moves() -> u64 eff [Fail[RuntimeError]] {
    let mut s: ChunkSeq[u32] = ChunkSeq::new[u32]();
    s.push(1);
    s.push(2);
    s.push(3);
    s.push(4);
    drain_front(inout s, 1);
    let mut bytes: ChunkSeq[u8] = ChunkSeq::new[u8]();
    bytes.resize(12, 7);
    shift(inout bytes.as_slice_mut(), 4, 10, 1);
    let mut p = Pkt { data: bytes, n: 0 };
    let ok = back(inout p, 3);
    let no = back(inout p, 40);
    let mut t: u64 = 0;
    if ok {
        t = wrapping_add(t, 1);
    }
    if no {
        t = wrapping_add(t, 2);
    }
    shift(inout p.data.as_slice_mut(), 6, 4, 0);
    wrapping_add(wrapping_add(t, s.len()), p.data.len())
}

fn main() -> i64 {
    let s = handle Fail[RuntimeError] in { moves() } with { return v => v, raise(e, k) => 4141, };
    wrapping_i64(s)
}
";

#[test]
fn vesper_copy_within_matches() {
    big_stack(|| {
        for made in [false, true] {
            MADE_POOLS.with(|m| m.set(made));
            let parsed = vesper::parser::parse(COPY_WITHIN);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let before = EMITTED_HERE.with(std::cell::Cell::get);
            let total = both("copy_within", &checked.world, true);
            let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
            eprintln!(
                "copy_within (made pools {made}): {}; {emitted} functions emitted from Vesper",
                total.summary()
            );
            let ran = if cross() { 0 } else { 2 };
            assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
            let min_emitted = if cross() {
                MIN_COPY_WITHIN_EMITTED / 2
            } else {
                MIN_COPY_WITHIN_EMITTED
            };
            assert!(
                emitted >= min_emitted,
                "only {emitted} copy_within functions came from Vesper (expected {min_emitted})"
            );
            assert!(total.is_clean(), "{}", total.summary());
        }
        MADE_POOLS.with(|m| m.set(false));
    });
}

/// `COPY_WITHIN`'s functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_COPY_WITHIN_EMITTED: u64 = 8;

/// Fixed-width writes (#2653): warp's `vi_put` (`try_write_u16_be` to
/// `try_write_u64_be` into a slice lent `inout`, their fit unused) and
/// `w_u64`, checked little- and big-endian writes raising
/// `IndexOutOfBounds` when the width does not fit, a total write's fit
/// used, a `ChunkSeq` receiver and a field receiver.
const WIDE_WRITE: &str = "
copy struct Frame {
    data: ChunkSeq[u8],
    n: u64,
}

fn vi_put(value: u64, len: u64, inout r#out: Slice[u8], at: u64) {
    if len == 1 {
        r#out.try_set(at, wrapping_u8(value));
    } else if len == 2 {
        r#out.try_write_u16_be(at, wrapping_u16(value | 16384));
    } else if len == 4 {
        r#out.try_write_u32_be(at, wrapping_u32(value | 2147483648));
    } else {
        r#out.try_write_u64_be(at, value | 13835058055282163712);
    }
}

fn w_u64(inout r#out: Slice[u8], at: u64, v: u64) -> u64 {
    let _w = r#out.try_write_u64_be(at, v);
    wrapping_add(at, 8)
}

fn put_le(inout r#out: Slice[u8], at: u64, v: u32) eff [Fail[RuntimeError]] {
    r#out.write_u32_le(at, v);
    r#out.write_u16_be(wrapping_add(at, 4), wrapping_u16(v));
}

fn fits(inout r#out: Slice[u8], at: u64) -> bool {
    r#out.try_write_u64_le(at, 77)
}

fn stamp(inout f: Frame, v: u64) eff [Fail[RuntimeError]] {
    f.data.write_u64_be(0, v);
    let _t = f.data.try_write_u16_le(8, wrapping_u16(v));
}

fn writes() -> u64 eff [Fail[RuntimeError]] {
    let mut bytes: ChunkSeq[u8] = ChunkSeq::new[u8]();
    bytes.resize(24, 0);
    vi_put(5, 1, inout bytes.as_slice_mut(), 0);
    vi_put(300, 2, inout bytes.as_slice_mut(), 1);
    vi_put(70000, 4, inout bytes.as_slice_mut(), 3);
    vi_put(1 << 40, 8, inout bytes.as_slice_mut(), 7);
    let at = w_u64(inout bytes.as_slice_mut(), 15, 99);
    put_le(inout bytes.as_slice_mut(), 2, 4096);
    bytes.write_u16_le(0, 513);
    let ok = fits(inout bytes.as_slice_mut(), 16);
    let no = fits(inout bytes.as_slice_mut(), 20);
    let mut f = Frame { data: bytes, n: 0 };
    stamp(inout f, 1234567);
    let mut t: u64 = 0;
    if ok {
        t = wrapping_add(t, 1);
    }
    if no {
        t = wrapping_add(t, 2);
    }
    put_le(inout f.data.as_slice_mut(), 22, 1);
    wrapping_add(wrapping_add(t, at), f.data.len())
}

fn main() -> i64 {
    let s = handle Fail[RuntimeError] in { writes() } with { return v => v, raise(e, k) => 4141, };
    wrapping_i64(s)
}
";

#[test]
fn vesper_wide_write_matches() {
    big_stack(|| {
        for made in [false, true] {
            MADE_POOLS.with(|m| m.set(made));
            let parsed = vesper::parser::parse(WIDE_WRITE);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let before = EMITTED_HERE.with(std::cell::Cell::get);
            let total = both("wide_write", &checked.world, true);
            let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
            eprintln!(
                "wide_write (made pools {made}): {}; {emitted} functions emitted from Vesper",
                total.summary()
            );
            let ran = if cross() { 0 } else { 2 };
            assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
            let min_emitted = if cross() {
                MIN_WIDE_WRITE_EMITTED / 2
            } else {
                MIN_WIDE_WRITE_EMITTED
            };
            assert!(
                emitted >= min_emitted,
                "only {emitted} wide_write functions came from Vesper (expected {min_emitted})"
            );
            assert!(total.is_clean(), "{}", total.summary());
        }
        MADE_POOLS.with(|m| m.set(false));
    });
}

/// `WIDE_WRITE`'s functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_WIDE_WRITE_EMITTED: u64 = 20;

/// A sub-slice lent `inout` to a direct call (#2653): tensor's `attend`
/// (`softmax(inout scores[s0..s0 + tokens])`), here a recursive `bump`
/// (so the inliner leaves the call) lending its own tail, and a caller
/// lending a view of its `inout` slice parameter.
const SUB_SLICE_LENT: &str = "
fn get(in xs: Slice[u32], k: u64) -> u32 {
    match xs.try_get(k) {
        Option::Some(v) => v,
        Option::None => 0,
    }
}

fn bump(inout xs: Slice[u32], d: u64) {
    let n = xs.len();
    let _s = xs.try_set(0, wrapping_add(wrapping_mul(get(in xs, 0), 3), wrapping_u32(d)));
    if d > 0 && n > 1 {
        bump(inout xs[1..n], wrapping_sub(d, 1));
    }
}

fn attend(inout scores: Slice[u32], s0: u64, tokens: u64) -> u64 {
    bump(inout scores[s0..wrapping_add(s0, tokens)], tokens);
    wrapping_add(s0, tokens)
}

fn sum(in xs: Slice[u32]) -> u64 {
    let mut t: u64 = 0;
    for i in 0..xs.len() {
        t = wrapping_add(t, widen_u64(get(in xs, i)));
    }
    t
}

fn grown(n: u64) -> u64 {
    let mut s: ChunkSeq[u32] = ChunkSeq::new[u32]();
    s.resize(n, 3);
    let t = attend(inout s.as_slice_mut(), 2, 3);
    let u = attend(inout s.as_slice_mut(), 1, 2);
    bump(inout s.as_slice_mut(), 4);
    wrapping_add(wrapping_add(t, u), sum(in s.as_slice()))
}

fn main() -> i64 {
    wrapping_i64(grown(7))
}
";

#[test]
fn vesper_sub_slice_lent_matches() {
    big_stack(|| {
        for made in [false, true] {
            MADE_POOLS.with(|m| m.set(made));
            let parsed = vesper::parser::parse(SUB_SLICE_LENT);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let before = EMITTED_HERE.with(std::cell::Cell::get);
            let total = both("sub_slice_lent", &checked.world, true);
            let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
            eprintln!(
                "sub_slice_lent (made pools {made}): {}; {emitted} functions emitted from Vesper",
                total.summary()
            );
            let ran = if cross() { 0 } else { 2 };
            assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
            let min_emitted = if cross() {
                MIN_SUB_SLICE_LENT_EMITTED / 2
            } else {
                MIN_SUB_SLICE_LENT_EMITTED
            };
            assert!(
                emitted >= min_emitted,
                "only {emitted} sub_slice_lent functions came from Vesper (expected {min_emitted})"
            );
            assert!(total.is_clean(), "{}", total.summary());
        }
        MADE_POOLS.with(|m| m.set(false));
    });
}

/// `SUB_SLICE_LENT`'s functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_SUB_SLICE_LENT_EMITTED: u64 = 17;

/// The hoisted, fixed-width and field-receiver fixtures planned from the
/// pool rows Stage 2 makes (#2653): `bounds_hoist`'s access codes
/// (`PoolKind::Hoisted`) and lowering's sequence rows
/// (`PoolKind::MakeSeq`) plan as the walk's labels do.
#[test]
fn vesper_made_pool_rows_match() {
    big_stack(|| {
        MADE_POOLS.with(|m| m.set(true));
        for (name, source, min) in [
            (
                "made_hoisted_reads",
                HOISTED_READS,
                MIN_HOISTED_READS_EMITTED,
            ),
            ("made_wide_reads", WIDE_READS, MIN_WIDE_READS_EMITTED),
            ("made_field_push", FIELD_PUSH, MIN_FIELD_PUSH_EMITTED),
            ("made_field_extend", FIELD_EXTEND, MIN_FIELD_EXTEND_EMITTED),
        ] {
            let parsed = vesper::parser::parse(source);
            assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
            let checked = vesper::check::check(&parsed.module);
            assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
            let before = EMITTED_HERE.with(std::cell::Cell::get);
            let total = both(name, &checked.world, true);
            let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
            eprintln!(
                "{name}: {}; {emitted} functions emitted from Vesper",
                total.summary()
            );
            let ran = if cross() { 0 } else { 2 };
            assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
            let min_emitted = if cross() { min / 2 } else { min };
            assert!(
                emitted >= min_emitted,
                "only {emitted} {name} functions came from Vesper (expected {min_emitted})"
            );
            assert!(total.is_clean(), "{}", total.summary());
        }
    });
}

/// Byte scans (`SeqOp::FindByte`, `SeqOp::FindEither`, #2653): a
/// `find_either` returned as its `Option`, as prism's decoder `crlf`
/// reads, and `find_byte` of a slice and a `ChunkSeq` matched at once;
/// the optimize path scans 16 bytes at a time.
const FIND_BYTES: &str = "
fn crlf(in s: Slice[u8]) -> Option[u64] {
    s.find_either(13, 10)
}

fn first_or(in s: Slice[u8], b: u8, none: u64) -> u64 {
    match s.find_byte(b) {
        Option::Some(i) => i,
        Option::None => none,
    }
}

fn seq_first(in s: ChunkSeq[u8], b: u8) -> u64 {
    match s.find_byte(b) {
        Option::Some(i) => i,
        Option::None => 99,
    }
}

fn main() -> i64 {
    let mut s: ChunkSeq[u8] = ChunkSeq::new[u8]();
    for i in 0..40 {
        s.push(65);
    }
    s.push(13);
    s.push(10);
    let at = match crlf(in s.as_slice()) {
        Option::Some(i) => i,
        Option::None => 7,
    };
    wrapping_i64(at ^ first_or(in s.as_slice(), 10, 3) ^ seq_first(in s, 66))
}
";

#[test]
fn vesper_find_bytes_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FIND_BYTES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("find_bytes", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "find_bytes: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_FIND_BYTES_EMITTED / 2
        } else {
            MIN_FIND_BYTES_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} byte-scan functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `FIND_BYTES`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host: the three
/// scanners.
const MIN_FIND_BYTES_EMITTED: u64 = 12;

/// `find_not_in` of a slice and a `ChunkSeq` (#3407, response's
/// `response_plan_header`): a class of low bytes, one with the high half,
/// returned as its `Option`; the optimize path scans 16 bytes at a time.
const FIND_NOT_IN: &str = "
fn word_end(in s: Slice[u8]) -> Option[u64] {
    s.find_not_in(18446744073709551615, 18446744073709551615, false)
}

fn digits_end(in s: ChunkSeq[u8], high: bool) -> u64 {
    match s.find_not_in(18428729675200069632, 0, high) {
        Option::Some(i) => i,
        Option::None => 99,
    }
}

fn main() -> i64 {
    let mut s: ChunkSeq[u8] = ChunkSeq::new[u8]();
    for i in 0..40 {
        s.push(48);
    }
    s.push(200);
    s.push(32);
    let at = match word_end(in s.as_slice()) {
        Option::Some(i) => i,
        Option::None => 7,
    };
    wrapping_i64(at ^ digits_end(in s, true) ^ digits_end(in s, false))
}
";

#[test]
fn vesper_find_not_in_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FIND_NOT_IN);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("find_not_in", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "find_not_in: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_FIND_NOT_IN_EMITTED / 2
        } else {
            MIN_FIND_NOT_IN_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} find_not_in functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `FIND_NOT_IN`'s functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_FIND_NOT_IN_EMITTED: u64 = 6;

/// `fill` of a byte slice lent `inout` (grammar's `pk_unpack_into`), a
/// word `ChunkSeq`, a four-byte `ChunkSeq` and a sub-slice (#3407).
const FILL_SEQS: &str = "
fn zero(inout s: Slice[u8]) {
    s.fill(0);
}

fn words(inout s: ChunkSeq[u64], v: u64) -> u64 {
    s.fill(v);
    s.len()
}

fn quarters(n: u64) -> u64 {
    let mut s: ChunkSeq[u32] = ChunkSeq::new[u32]();
    for i in 0..n {
        s.push(5);
    }
    s.fill(9);
    s.len()
}

fn ranged(inout s: Slice[u8], lo: u64, hi: u64) -> bool {
    s.try_fill(lo, hi, 7)
}

fn sum(in s: Slice[u8]) -> u64 {
    s.sum_be16()
}

fn main() -> i64 {
    let mut b: ChunkSeq[u8] = ChunkSeq::new[u8]();
    for i in 0..20 {
        b.push(165);
    }
    let r = ranged(inout b[2..12], 1, 5);
    let t = sum(in b.as_slice());
    zero(inout b[4..9]);
    let mut w: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..6 {
        w.push(i);
    }
    let flag = if r { 1 } else { 0 };
    wrapping_i64(words(inout w, 3) ^ quarters(7) ^ b.len() ^ t ^ flag)
}
";

#[test]
fn vesper_fill_seqs_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FILL_SEQS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("fill_seqs", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "fill_seqs: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_FILL_SEQS_EMITTED / 2
        } else {
            MIN_FILL_SEQS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} fill functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `FILL_SEQS`' functions emitted from Vesper on this test's thread, both
/// settings, both comparisons of a JIT-running host.
const MIN_FILL_SEQS_EMITTED: u64 = 6;

/// `resize` of a `ChunkSeq` field of an `inout` struct (#3407,
/// bounds_hoist's `self.flags.resize(..)`), growing past its capacity and
/// shrinking.
const RESIZE_FIELDS: &str = "
struct Tables {
    flags: ChunkSeq[u8],
    map: ChunkSeq[u64],
}

fn grow(inout t: Tables, n: u64) -> u64 {
    t.flags.resize(n, 1);
    t.map.resize(n, 7);
    t.flags.len() ^ t.map.len()
}

fn main() -> i64 {
    let mut t = Tables { flags: ChunkSeq::new[u8](), map: ChunkSeq::new[u64]() };
    t.map.push(3);
    let a = grow(inout t, 40);
    let b = grow(inout t, 5);
    let c = grow(inout t, 90);
    wrapping_i64(a ^ b ^ c ^ t.map.len())
}
";

#[test]
fn vesper_resize_fields_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(RESIZE_FIELDS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("resize_fields", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "resize_fields: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_RESIZE_FIELDS_EMITTED / 2
        } else {
            MIN_RESIZE_FIELDS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} field resize functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `RESIZE_FIELDS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_RESIZE_FIELDS_EMITTED: u64 = 2;

/// Sequence fields of `in` struct parameters read once at entry (#2873,
/// crucible's `Fuzzer::cmp_row`, h3's `capsule_reader_core_at_boundary`):
/// `seq_entry_view` loads the field's handle at entry, and every access
/// in the loop takes it as its receiver.
const FIELD_VIEWS: &str = "
struct Bag {
    width: u64,
    xs: ChunkSeq[u64]
}
fn at(in s: Slice[u64], i: u64) -> u64 {
    match s.try_get(i) {
        Option::Some(v) => v,
        Option::None => 0,
    }
}
fn bag_sum(in b: Bag) -> u64 {
    let mut s: u64 = 0;
    let mut j: u64 = 0;
    loop {
        if j >= b.width {
            break;
        }
        s = wrapping_add(s, at(in b.xs.as_slice(), j));
        j = wrapping_add(j, 1);
    }
    s
}
fn bag_first(in b: Bag) -> u64 {
    wrapping_add(at(in b.xs.as_slice(), 0), b.width)
}
fn main() -> u64 {
    let mut xs: ChunkSeq[u64] = ChunkSeq::new[u64]();
    xs.push(3);
    xs.push(4);
    let b = Bag { width: 2, xs: xs };
    wrapping_add(bag_sum(in b), bag_first(in b))
}
";

#[test]
fn vesper_sequence_field_views_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FIELD_VIEWS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("field views", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "field views: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() { 4 } else { 8 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// 128-bit division and remainder (`Codegen::wide_divide`), the shape of
/// the prelude's `checked_mul_u128` (highlight, hybrid_parse): one
/// division per function by a nonzero divisor, each of the word
/// algorithm's paths reached from `main`.
const WIDE_DIVISIONS: &str = "
fn tenth(x: u128) -> u128 {
    x / 10
}
fn digit(x: u128) -> u128 {
    x % 10
}
fn by_wide(x: u128) -> u128 {
    x / 55340232221128654851
}
fn by_word(x: u128) -> u128 {
    x % 18446744073709551557
}
fn signed_seventh(x: i128) -> i128 {
    x / -7
}
fn signed_rem(x: i128) -> i128 {
    x % 7
}
fn divmod_u128(a: u128) -> u64 {
    let q = a / 10;
    let r = a % 10;
    wrapping_u64(q ^ r)
}
fn divmod_i128(a: i128) -> u64 {
    let q = a / -7;
    let r = a % -7;
    wrapping_u64(q ^ r)
}
fn repeat_div_u128(a: u128) -> u128 {
    wrapping_add(a / 11, a / 11)
}
fn product(a: u128, b: u128) -> u64 {
    match checked_mul_u128(a, b) {
        Option::Some(p) => wrapping_u64(p),
        Option::None => 1,
    }
}
fn signed_product(a: i128, b: i128) -> u64 {
    match checked_mul_i128(a, b) {
        Option::Some(p) => wrapping_u64(p),
        Option::None => 2,
    }
}
fn main() -> u64 {
    let big: u128 = rotate_right(widen_u128(7), 3);
    let n: i128 = wrapping_i128(big);
    let mut s: u64 = wrapping_u64(tenth(big)) ^ wrapping_u64(digit(big)) ^ wrapping_u64(tenth(widen_u128(99)));
    s = s ^ wrapping_u64(by_wide(big)) ^ wrapping_u64(by_word(big)) ^ wrapping_u64(by_word(widen_u128(5)));
    s = s ^ wrapping_u64(signed_seventh(n)) ^ wrapping_u64(signed_rem(n)) ^ wrapping_u64(signed_rem(widen_i128(-30)));
    s = s ^ divmod_u128(big) ^ divmod_i128(n) ^ wrapping_u64(repeat_div_u128(big));
    s = s ^ product(big, widen_u128(3)) ^ product(big, big) ^ product(widen_u128(0), big);
    s ^ signed_product(n, widen_i128(-1)) ^ signed_product(widen_i128(-5), widen_i128(6))
}
";

#[test]
fn vesper_wide_divisions_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(WIDE_DIVISIONS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("wide divisions", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "wide divisions: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_WIDE_DIVISIONS_EMITTED / 2
        } else {
            MIN_WIDE_DIVISIONS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} wide division functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `WIDE_DIVISIONS`' functions emitted from Vesper, both settings, both
/// comparisons of a JIT-running host.
const MIN_WIDE_DIVISIONS_EMITTED: u64 = 34;

/// Range-checked shifts (`Codegen::shift`, #2873): an amount the checker
/// cannot prove below the kind's width raises `Fail[ArithOverflow]`, the
/// shape of beacon's `bin_range`.
const CHECKED_SHIFTS: &str = "
fn width(octave: u64) -> u64 eff [Fail[ArithOverflow]] {
    let one: u64 = 1;
    one << (octave - 4)
}
fn down(x: u32, n: u32) -> u32 eff [Fail[ArithOverflow]] {
    x >> n
}
fn arith(x: i64, n: i64) -> i64 eff [Fail[ArithOverflow]] {
    x >> n
}
fn small(x: u8, n: u8) -> u8 eff [Fail[ArithOverflow]] {
    x << n
}
fn main() -> i64 {
    handle Fail[ArithOverflow] in {
        wrapping_i64(width(9)) ^ widen_i64(down(4096, 3)) ^ arith(-64, 2)
            ^ widen_i64(small(3, 2)) ^ wrapping_i64(width(80))
    } with {
        return value => value,
        raise(overflow, resume) => -1,
    }
}
";

#[test]
fn vesper_checked_shifts_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(CHECKED_SHIFTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("checked shifts", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "checked shifts: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_CHECKED_SHIFTS_EMITTED / 2
        } else {
            MIN_CHECKED_SHIFTS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} checked shift functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `CHECKED_SHIFTS`' functions emitted from Vesper, both settings, both
/// comparisons of a JIT-running host.
const MIN_CHECKED_SHIFTS_EMITTED: u64 = 16;

/// Calls of `fail_only` callees with a struct or enum result written
/// through the result pointer (#2873), as bench's `analyze_pairs`: the
/// storage first, the failure record last, the failure raised again.
const FAILING_SRET_CALLS: &str = "
enum Oops {
    Empty,
    Big,
}
struct Stats {
    total: u64,
    count: u64,
    top: u64,
}
fn do_stats(in xs: Slice[u64], cap: u64) -> Stats eff [Fail[Oops]] {
    if xs.len() == 0 {
        Fail::raise(Oops::Empty);
    }
    let mut total: u64 = 0;
    let mut top: u64 = 0;
    for x in xs {
        if x > cap {
            Fail::raise(Oops::Big);
        }
        total = wrapping_add(total, x);
        if x > top {
            top = x;
        }
    }
    Stats { total: total, count: xs.len(), top: top }
}
fn stats(in xs: Slice[u64], cap: u64) -> Stats eff [Fail[Oops]] {
    do_stats(in xs, cap)
}
fn top_of(in xs: Slice[u64]) -> u64 eff [Fail[Oops]] {
    let s = stats(in xs, 100);
    s.top
}
fn spread(in xs: Slice[u64]) -> u64 eff [Fail[Oops]] {
    let s = stats(in xs, 100);
    wrapping_sub(wrapping_add(s.top, s.total), s.count)
}
fn main() -> i64 {
    let mut v: ChunkSeq[u64] = ChunkSeq::new[u64]();
    v.push(3);
    v.push(9);
    v.push(4);
    let mut big: ChunkSeq[u64] = ChunkSeq::new[u64]();
    big.push(500);
    let empty: ChunkSeq[u64] = ChunkSeq::new[u64]();
    handle Fail[Oops] in {
        wrapping_i64(spread(in v.as_slice())) ^ wrapping_i64(spread(in big.as_slice()))
            ^ wrapping_i64(spread(in empty.as_slice())) ^ wrapping_i64(top_of(in v.as_slice()))
    } with {
        return value => value,
        raise(error, resume) => match error {
            Oops::Empty => 1000,
            Oops::Big => 2000,
        },
    }
}
";

#[test]
fn vesper_failing_sret_calls_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FAILING_SRET_CALLS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("failing sret calls", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "failing sret calls: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_FAILING_SRET_EMITTED / 2
        } else {
            MIN_FAILING_SRET_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} failing sret call functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `FAILING_SRET_CALLS`' functions emitted from Vesper, both settings,
/// both comparisons of a JIT-running host.
const MIN_FAILING_SRET_EMITTED: u64 = 8;

/// A sequence local lent `inout` to a call (#2909), as flux's `cdc_ingest`
/// lends its cursor and stats to `cdc_decode`: the handle word goes through
/// a slot and is read back after the call.
const LENT_SEQ_CALLS: &str = "
fn fill(inout r#out: ChunkSeq[u64], n: u64) {
    for i in 0..n {
        r#out.push(i);
    }
}
fn ingest(inout next: ChunkSeq[u64], inout stats: ChunkSeq[i64], n: u64) {
    fill(inout next, n);
    stats.push(wrapping_i64(n));
}
fn total(n: u64) -> u64 {
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    fill(inout s, n);
    s.len()
}
fn main() -> i64 {
    let mut next: ChunkSeq[u64] = ChunkSeq::new[u64]();
    let mut stats: ChunkSeq[i64] = ChunkSeq::new[i64]();
    ingest(inout next, inout stats, 3);
    wrapping_i64(wrapping_add(wrapping_add(next.len(), total(4)), stats.len()))
}
";

#[test]
fn vesper_lent_seq_calls_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(LENT_SEQ_CALLS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("lent seq calls", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "lent seq calls: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_LENT_SEQ_EMITTED / 2
        } else {
            MIN_LENT_SEQ_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} lent seq call functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `LENT_SEQ_CALLS`' functions emitted from Vesper, both settings, both
/// comparisons of a JIT-running host.
const MIN_LENT_SEQ_EMITTED: u64 = 10;

/// Calls whose struct or sequence result owns a sequence (#2909), as
/// semver's `compare`, aura's `audit_tree` and the hybrid modules'
/// `*_input_new` hand on their helpers' results: written through the
/// caller's own result pointer, a field of it, or zeroed fresh storage. A
/// local bound to such a result (`class_of`, `classify`) needs its fields
/// dropped, so those functions stay with the walk.
const OWNED_RESULT_CALLS: &str = "
struct Q {
    class: u64,
    issues: ChunkSeq[u64],
    pool: ChunkSeq[u8],
}
struct Input {
    q: Q,
    tag: u64,
}
struct Pair {
    a: u64,
    b: u32,
}
struct Rows {
    rows: ChunkSeq[Pair],
    n: u64,
}
fn rows_new(n: u64) -> Rows {
    let mut rows: ChunkSeq[Pair] = ChunkSeq::new[Pair]();
    rows.push(Pair { a: n, b: 1 });
    Rows { rows: rows, n: n }
}
fn rows_n(n: u64) -> u64 {
    let r = rows_new(n);
    wrapping_add(r.n, r.rows.len())
}
fn q_new(class: u64) -> Q {
    let mut issues: ChunkSeq[u64] = ChunkSeq::new[u64]();
    issues.push(class);
    Q { class: class, issues: issues, pool: ChunkSeq::new[u8]() }
}
fn compare(class: u64) -> Q {
    q_new(class)
}
fn input_new() -> Input {
    Input { q: q_new(3), tag: 7 }
}
fn bytes_of(in input: Slice[u8]) -> ChunkSeq[u8] {
    let mut r#out: ChunkSeq[u8] = ChunkSeq::new[u8]();
    r#out.extend(in input);
    r#out
}
fn interface_file(in input: Slice[u8]) -> ChunkSeq[u8] {
    bytes_of(in input)
}
fn q_class(in q: Q) -> u64 {
    wrapping_add(q.class, q.issues.len())
}
struct Tagged {
    label: String,
    n: u64,
    inner: Q,
}
fn tagged(n: u64) -> Tagged {
    let mut label = \"\";
    label.reserve(n);
    Tagged { label: label, n: n, inner: q_new(n) }
}
fn grow(inout q: Q) {
    q.issues.push(9);
}
fn grown(n: u64) -> u64 {
    let mut q = q_new(n);
    grow(inout q);
    q.issues.len()
}
fn named(n: u64) -> u64 {
    let t = tagged(n);
    wrapping_add(t.n, t.inner.class)
}
fn looped(n: u64) -> u64 {
    let mut s: u64 = 0;
    for i in 0..n {
        let q = q_new(i);
        s = wrapping_add(s, q.class);
    }
    s
}
fn early(n: u64) -> u64 {
    let q = q_new(n);
    if n > 3 {
        return 1;
    }
    q.class
}
enum Slot {
    Empty,
    Full(ChunkSeq[u64]),
}
struct Held {
    slot: Slot,
    n: u64,
}
fn held(n: u64) -> Held {
    Held { slot: Slot::Empty, n: n }
}
fn held_n(n: u64) -> u64 {
    let h = held(n);
    h.n
}
fn moved(n: u64) -> Q {
    let q = q_new(n);
    q
}
fn eat(q: Q) -> u64 {
    q.class
}
fn eaten(n: u64) -> u64 {
    let q = q_new(n);
    eat(q)
}
fn class_of(class: u64) -> u64 {
    let q = q_new(class);
    q.class
}
fn classify(class: u64) -> u64 {
    let q = q_new(class);
    q_class(in q)
}
fn main() -> i64 {
    let q = compare(2);
    let c0 = wrapping_add(wrapping_add(classify(4), class_of(5)), wrapping_add(grown(2), named(3)));
    let c1 = wrapping_add(wrapping_add(looped(4), early(2)), wrapping_add(early(5), held_n(6)));
    let c2 = wrapping_add(wrapping_add(eaten(2), moved(3).class), rows_n(4));
    let c = wrapping_add(c0, wrapping_add(c1, c2));
    let i = input_new();
    let mut text: ChunkSeq[u8] = ChunkSeq::new[u8]();
    text.push(5);
    text.push(6);
    let f = interface_file(in text.as_slice());
    wrapping_i64(wrapping_add(wrapping_add(q.class, i.tag), wrapping_add(i.q.class, wrapping_add(f.len(), c))))
}
";

#[test]
fn vesper_owned_result_calls_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(OWNED_RESULT_CALLS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("owned result calls", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "owned result calls: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_OWNED_RESULT_EMITTED / 2
        } else {
            MIN_OWNED_RESULT_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} owned result call functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `OWNED_RESULT_CALLS`' functions emitted from Vesper, both settings,
/// both comparisons of a JIT-running host.
const MIN_OWNED_RESULT_EMITTED: u64 = 38;

/// `ChunkSeq::clear` of one-word elements (#2653): of an `inout`
/// parameter, as forge's `delimiters` clears its stack, and of a local.
const CLEAR_SEQS: &str = "
fn reset(inout s: ChunkSeq[u64], x: u64) -> u64 {
    s.push(x);
    s.clear();
    s.push(wrapping_add(x, 1));
    s.len()
}

fn local_clear(n: u64) -> u64 {
    let mut s: ChunkSeq[u32] = ChunkSeq::new[u32]();
    for i in 0..n {
        s.push(7);
    }
    s.clear();
    s.len()
}

fn wide_clear(inout s: ChunkSeq[i128], x: i128) -> u64 {
    s.push(x);
    s.clear();
    s.push(wrapping_add(x, 1));
    s.len()
}

fn main() -> i64 {
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(3);
    let mut w: ChunkSeq[i128] = ChunkSeq::new[i128]();
    wrapping_i64(reset(inout s, 4) ^ local_clear(5) ^ s.len() ^ wide_clear(inout w, 6))
}
";

#[test]
fn vesper_clear_seqs_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(CLEAR_SEQS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("clear_seqs", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "clear_seqs: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_CLEAR_SEQS_EMITTED / 2
        } else {
            MIN_CLEAR_SEQS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} clearing functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `CLEAR_SEQS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host (7 locally,
/// none before `SEQ_CLEAR`).
const MIN_CLEAR_SEQS_EMITTED: u64 = 6;

/// `ChunkSeq::truncate` of elements with nothing to drop (#3407): of an
/// `inout` parameter (forge's `fg_resolve`), of a local and of a struct
/// field, with a length that shortens and one that does not.
const TRUNCATE_SEQS: &str = "
struct Stack {
    items: ChunkSeq[u64],
}

fn cut(inout s: ChunkSeq[u64], keep: u64) -> u64 {
    s.truncate(keep);
    s.len()
}

fn local_cut(n: u64, keep: u32) -> u64 {
    let mut s: ChunkSeq[u32] = ChunkSeq::new[u32]();
    for i in 0..n {
        s.push(7);
    }
    s.truncate(widen_u64(keep));
    s.len()
}

fn field_cut(inout st: Stack, keep: u64) -> u64 {
    st.items.truncate(keep);
    st.items.len()
}

fn main() -> i64 {
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(3);
    s.push(4);
    s.push(5);
    let mut st = Stack { items: ChunkSeq::new[u64]() };
    st.items.push(1);
    st.items.push(2);
    wrapping_i64(cut(inout s, 2) ^ cut(inout s, 9) ^ local_cut(5, 3) ^ field_cut(inout st, 1))
}
";

#[test]
fn vesper_truncate_seqs_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(TRUNCATE_SEQS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("truncate_seqs", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "truncate_seqs: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_TRUNCATE_SEQS_EMITTED / 2
        } else {
            MIN_TRUNCATE_SEQS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} truncating functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `TRUNCATE_SEQS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_TRUNCATE_SEQS_EMITTED: u64 = 6;

/// Product locals, narrow field reads and bound continuations in a
/// handler's graphs (#2829): a struct local lent `inout` in the handled
/// body (`bumped`), a struct error whose narrow field the `raise` clause
/// reads (`kind_of`), narrow field reads of a parameter and a local
/// (`kinded`, `local_kind`), and a `raise(error, resume)` clause taken at
/// two raises (`resumed`), and narrow field reads of a call's struct
/// result inside and outside a handler (`probe`, `tag_kind`).
const HANDLED_PRODUCTS: &str = "
copy struct Status {
    code: i32,
    ok: bool
}
struct Out {
    status: Status,
    n: u64
}
copy struct Err {
    kind: u8,
    at: u64
}
struct Pair {
    a: u64,
    b: u64
}
fn run(x: u64) -> Out eff [Fail[ArithOverflow]] {
    let y = x * 4611686018427387904;
    Out { status: Status { code: -3, ok: x > 1 }, n: y }
}
fn probe(x: u64) -> u64 {
    handle Fail[ArithOverflow] in {
        let r#out = run(x);
        let c = r#out.status.code;
        let k = if c == -3 { 5 } else { 6 };
        if r#out.status.ok { wrapping_add(r#out.n, k) } else { k }
    } with {
        return v => v,
        raise(_, _) => 9,
    }
}
fn bump(inout p: Pair, by: u64) {
    p.a = wrapping_add(p.a, by);
    p.b = wrapping_add(p.b, 1);
}
fn grow(x: u64) -> u64 eff [Fail[ArithOverflow]] {
    x * 4611686018427387904
}
fn bumped(x: u64) -> u64 {
    handle Fail[ArithOverflow] in {
        let mut p = Pair { a: x, b: 0 };
        bump(inout p, grow(x));
        bump(inout p, 2);
        wrapping_add(p.a, p.b)
    } with {
        return v => v,
        raise(_, _) => 11,
    }
}
fn resumed(x: u64) -> u64 {
    handle Fail[ArithOverflow] in {
        wrapping_add(grow(x), grow(wrapping_add(x, 1)))
    } with {
        return v => v,
        raise(error, resume) => 13,
    }
}
fn check(x: u64) -> u64 eff [Fail[Err]] {
    if x > 3 {
        Fail::raise(Err { kind: 4, at: x });
    }
    wrapping_add(x, 1)
}
fn kind_of(x: u64) -> u64 {
    handle Fail[Err] in {
        check(x)
    } with {
        return v => v,
        raise(e, _) => wrapping_add(1000, widen_u64(e.kind)),
    }
}
struct Tag {
    t: u8,
    n: u64
}
fn local_kind(x: u8) -> u64 {
    let g = Tag { t: x, n: 1 };
    wrapping_add(g.n, widen_u64(g.t))
}
fn tag_of(x: u64) -> Tag {
    Tag { t: 7, n: x }
}
fn tag_kind(x: u64) -> u64 {
    let g = tag_of(x);
    wrapping_add(g.n, widen_u64(g.t))
}
fn kinded(in e: Err) -> u64 {
    wrapping_add(1000, widen_u64(e.kind))
}
fn main() -> u64 {
    let e = Err { kind: 2, at: 3 };
    kinded(in e) ^ local_kind(200) ^ resumed(0) ^ resumed(3) ^ probe(0) ^ probe(1) ^ probe(2) ^ bumped(0) ^ bumped(5) ^ kind_of(2) ^ kind_of(9) ^ tag_kind(5)
}
";

#[test]
fn vesper_handled_products_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(HANDLED_PRODUCTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("handled_products", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "handled_products: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // bumped, kind_of, kinded, local_kind, probe, resumed and tag_kind,
        // at least once in each build.
        let min_emitted = if cross() { 7 } else { 14 };
        assert!(
            emitted >= min_emitted,
            "only {emitted} handled-product functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `try_get` of struct elements fused with its `match` (#2653): the arm's
/// bind copies the element, as prism connection's `chunk_at` reads, and a
/// loop over a slice of structs whose read `bounds_hoist` proves in
/// bounds on the optimize path (`Hoisted(TryGet)`, warp's
/// `frame_check_ranges`).
const STRUCT_TRY_GETS: &str = "
copy struct Chunk {
    id: bool,
    sequence: u64,
    len: u64,
}

fn chunk_at(in c: ChunkSeq[Chunk], i: u64) -> Chunk {
    match c.try_get(i) {
        Option::Some(k) => k,
        Option::None => Chunk { id: false, sequence: 0, len: 0 },
    }
}

fn peek(in c: ChunkSeq[Chunk], i: u64) -> Option[Chunk] {
    c.try_get(i)
}

fn peek_slice(in s: Slice[Chunk], i: u64) -> Option[Chunk] {
    s.try_get(i)
}

fn total(in s: Slice[Chunk]) -> u64 {
    let mut acc: u64 = 0;
    for i in 0..s.len() {
        match s.try_get(i) {
            Option::Some(k) => {
                acc = wrapping_add(acc, wrapping_add(k.sequence, k.len));
            },
            Option::None => (),
        }
    }
    acc
}

fn main() -> i64 {
    let mut c: ChunkSeq[Chunk] = ChunkSeq::new[Chunk]();
    c.push(Chunk { id: true, sequence: 3, len: 4 });
    c.push(Chunk { id: false, sequence: 5, len: 6 });
    let k = chunk_at(in c, 1);
    let none = chunk_at(in c, 9);
    let mut seen: u64 = 0;
    match peek(in c, 0) {
        Option::Some(p) => {
            seen = wrapping_add(seen, p.len);
        },
        Option::None => (),
    }
    match peek_slice(in c.as_slice(), 7) {
        Option::Some(p) => {
            seen = wrapping_add(seen, p.len);
        },
        Option::None => {
            seen = wrapping_add(seen, 100);
        },
    }
    wrapping_i64(k.sequence ^ none.len ^ seen ^ total(in c.as_slice()))
}
";

#[test]
fn vesper_struct_try_gets_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(STRUCT_TRY_GETS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("struct_try_gets", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "struct_try_gets: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_STRUCT_TRY_GETS_EMITTED / 2
        } else {
            MIN_STRUCT_TRY_GETS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} struct-read functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `STRUCT_TRY_GETS`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host (6 locally, none
/// before struct elements fused).
const MIN_STRUCT_TRY_GETS_EMITTED: u64 = 8;

/// Byte comparisons (`SeqOp::BytesEq`, `SeqOp::EqIgnoreAsciiCase`,
/// `SeqOp::BytesCmp`, #2653): prism response's `eq_fold` folding case
/// against a literal's bytes, `eq` of a `ChunkSeq` and a slice, and the
/// three-way `cmp`; the optimize path compares 16 bytes at a time.
const COMPARE_BYTES: &str = "
fn eq_fold(in s: Slice[u8], in lit: Str) -> bool {
    if s.len() == lit.len() {
        return s.eq_ignore_ascii_case(in lit.as_bytes());
    }
    false
}

fn same(in a: ChunkSeq[u8], in b: Slice[u8]) -> bool {
    a.eq(in b)
}

fn order(in a: Slice[u8], in b: Slice[u8]) -> i32 {
    a.cmp(in b)
}

fn main() -> i64 {
    let mut s: ChunkSeq[u8] = ChunkSeq::new[u8]();
    for i in 0..20 {
        s.push(72);
    }
    let mut t: ChunkSeq[u8] = ChunkSeq::new[u8]();
    for i in 0..20 {
        t.push(104);
    }
    let a = if eq_fold(in s.as_slice(), \"hhhhhhhhhhhhhhhhhhhh\") { 1 } else { 0 };
    let b = if same(in s, in t.as_slice()) { 2 } else { 0 };
    let c = if order(in s.as_slice(), in t.as_slice()) < 0 { 4 } else { 0 };
    wrapping_add(wrapping_add(a, b), c)
}
";

#[test]
fn vesper_compare_bytes_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(COMPARE_BYTES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("compare_bytes", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "compare_bytes: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_COMPARE_BYTES_EMITTED / 2
        } else {
            MIN_COMPARE_BYTES_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} byte-compare functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `COMPARE_BYTES`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_COMPARE_BYTES_EMITTED: u64 = 12;

/// Interval views (`SeqOp::SubSlice`, #2653): `s[lo..end]` of a slice
/// handed to a scan, as prism target's `find` reads, and of a
/// `ChunkSeq`; an interval fault calls the sequence runtime.
const SUB_SLICES: &str = "
fn first_byte(in s: Slice[u8], b: u8) -> Option[u64] {
    s.find_byte(b)
}

fn find(in s: Slice[u8], lo: u64, hi: u64, b: u8) -> u64 {
    let end = if hi < s.len() { hi } else { s.len() };
    if lo < end {
        match first_byte(in s[lo..end], b) {
            Option::Some(i) => {
                return wrapping_add(lo, i);
            },
            Option::None => (),
        }
    }
    hi
}

fn tail_len(in s: ChunkSeq[u64], lo: u64) -> u64 {
    let t = s[lo..s.len()];
    t.len()
}

fn text_tail(in s: Str, lo: u64) -> u64 {
    let t = s[lo..s.len()];
    t.len()
}

fn string_mid(in s: String, lo: u64, hi: u64) -> u64 {
    let t = s[lo..hi];
    t.len()
}

fn word(in w: Slice[u64], i: u64) -> u64 {
    match w.try_get(i) {
        Option::Some(x) => x,
        Option::None => 0,
    }
}

fn apply(in text: Str, in replace: Slice[u64], in pool: Str, output: u64) -> String {
    let mut r#out = String::with_capacity(output);
    let mut cursor: u64 = 0;
    let mut at: u64 = 0;
    let count = replace.len() / 3;
    for i in 0..count {
        let w = wrapping_mul(i, 3);
        let start = word(in replace, w);
        let end = word(in replace, wrapping_add(w, 1));
        let len = word(in replace, wrapping_add(w, 2));
        r#out.push_str(text[cursor..start]);
        r#out.push_str(pool[at..wrapping_add(at, len)]);
        at = wrapping_add(at, len);
        cursor = end;
    }
    r#out.push_str(text[cursor..text.len()]);
    r#out
}

fn main() -> i64 {
    let mut s: ChunkSeq[u8] = ChunkSeq::new[u8]();
    for i in 0..30 {
        s.push(1);
    }
    s.push(9);
    let mut w: ChunkSeq[u64] = ChunkSeq::new[u64]();
    w.push(4);
    w.push(5);
    w.push(6);
    let mut r: ChunkSeq[u64] = ChunkSeq::new[u64]();
    r.push(1);
    r.push(3);
    r.push(2);
    wrapping_i64(find(in s.as_slice(), 2, 40, 9) ^ tail_len(in w, 1) ^ text_tail(in \"hello\", 2) ^ string_mid(in \"world\", 1, 4) ^ apply(in \"hello world\", in r.as_slice(), in \"XYZ\", 16).len())
}
";

#[test]
fn vesper_sub_slices_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SUB_SLICES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("sub_slices", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "sub_slices: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_SUB_SLICES_EMITTED / 2
        } else {
            MIN_SUB_SLICES_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} interval-view functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `SUB_SLICES`' functions emitted from Vesper on this test's thread,
/// both settings, both comparisons of a JIT-running host.
const MIN_SUB_SLICES_EMITTED: u64 = 12;

/// Scalars lent `in` to calls that are not pure (#1330, `keeps_in_home`):
/// `base` and `step` are lent inside a loop and also read apart from those
/// loans, so the walk keeps them in home slots; `once` lends `base` outside
/// the loop only, so it stays a register. The body plan keeps the same
/// homes (`body_homed`), which Cranelift lays out as frame slots even after
/// promoting them (Aegis `cbor::string`, `cca::platform_claims_node`).
const LENT_IN_LOOPS: &str = "
fn bound(x: u64, i: u64) -> u64 eff [Fail[ArithOverflow]] {
    if i == 0 {
        x + 1
    } else {
        bound(x, i - 1)
    }
}
fn looped(base: u64, n: u64) -> u64 eff [Fail[ArithOverflow]] {
    let mut s = base;
    let step = wrapping_add(base, 2);
    let mut i = 0;
    loop {
        if i == n {
            break;
        }
        s = wrapping_add(s, bound(base, i));
        s = wrapping_add(s, bound(step, 1));
        i = wrapping_add(i, 1);
    }
    wrapping_add(wrapping_add(s, base), step)
}
fn once(base: u64, n: u64) -> u64 eff [Fail[ArithOverflow]] {
    let s = bound(base, n);
    wrapping_add(s, base)
}
fn main() -> u64 {
    handle Fail[ArithOverflow] in {
        wrapping_add(looped(5, 3), once(7, 2))
    } with {
        return v => v,
        raise(_, _) => 0,
    }
}
";

#[test]
fn vesper_lent_in_loops_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(LENT_IN_LOOPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("lent_in_loops", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "lent_in_loops: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let looped = EMITTED_NAMES.with(|n| n.borrow().iter().filter(|f| *f == "looped").count());
        // `looped` in each build, from the optimize path's home rule.
        let min_looped = if cross() { 1 } else { 2 };
        assert!(
            looped >= min_looped,
            "`looped` came from Vesper {looped} times (expected {min_looped})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Calls with sequence-holding arguments (#3104): `count` lends a struct
/// that holds a `ChunkSeq` `in` (by its address, as a plain struct is), and
/// `fill` lends a `ChunkSeq` field of its `inout` struct to `grow` (the
/// address of the field's handle word, as `Codegen::address` gives it).
/// The port builder declined such calls (hybrid `codegen_export`
/// `interface_file`, alloc `book_alloc_elems`, hybrid `ir_check`
/// `ir_input_validate`).
const SEQUENCE_ARGUMENTS: &str = "
struct Bag { n: u64, items: ChunkSeq[u64] }
fn total(in b: Bag) -> u64 {
    wrapping_mul(b.n, 3)
}
fn count(in b: Bag) -> u64 {
    wrapping_add(total(in b), 1)
}
fn grow(inout s: ChunkSeq[u64], x: u64) {
    s.push(x);
}
fn fill(inout b: Bag, x: u64) {
    grow(inout b.items, x);
}
fn main() -> u64 {
    let mut b = Bag { n: 2, items: ChunkSeq::new[u64]() };
    fill(inout b, 4);
    fill(inout b, 9);
    count(in b)
}
";

/// The `SEQUENCE_ARGUMENTS` callers that must come from Vesper.
const SEQUENCE_ARGUMENT_CALLERS: [&str; 2] = ["count", "fill"];

#[test]
fn vesper_sequence_arguments_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SEQUENCE_ARGUMENTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("sequence_arguments", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.borrow().clone());
        eprintln!("sequence_arguments: {}; emitted {names:?}", total.summary());
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        for caller in SEQUENCE_ARGUMENT_CALLERS {
            assert!(
                names.iter().any(|f| f == caller),
                "`{caller}` was not emitted from Vesper: {names:?}"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Loop preheader hoists (#3132): `bounds_hoist::header_hoists` reads a
/// local slice or sequence and its header words once at the end of the
/// block that enters the loop (`seq_hoist_header`), and the loop's
/// accesses reuse the words. `scan` is diagnostics `check_name`'s shape,
/// a byte loop over a local `as_bytes` view; `total` loops over a local
/// sequence.
const PREHEADER_HOISTS: &str = "
fn byte(in t: Slice[u8], i: u64) -> u8 {
    match t.try_get(i) {
        Option::Some(x) => x,
        Option::None => 0,
    }
}
fn scan(in name: Str) -> u64 {
    let n = name.len();
    let b = name.as_bytes();
    let mut s: u64 = 0;
    for i in 0..n {
        let x = byte(in b, i);
        if x < 32 {
            s = wrapping_add(s, 1);
        }
    }
    s
}
fn total(k: u64) -> u64 {
    let mut v: ChunkSeq[u64] = ChunkSeq::new[u64]();
    v.push(k);
    v.push(wrapping_add(k, 3));
    let mut s: u64 = 0;
    for i in 0..v.len() {
        match v.try_get(i) {
            Option::Some(x) => { s = wrapping_add(s, x); }
            Option::None => {}
        }
    }
    s
}
struct Pool {
    items: ChunkSeq[u64],
    hits: u64,
}
fn count_over(in p: Pool, k: u64) -> u64 {
    let mut n: u64 = 0;
    for i in 0..p.items.len() {
        match p.items.try_get(i) {
            Option::Some(x) => {
                if x > k {
                    n = wrapping_add(n, 1);
                }
            }
            Option::None => {}
        }
    }
    n
}
fn main() -> u64 {
    wrapping_add(wrapping_add(scan(\"a\\tb\"), total(4)), count_over(in Pool { items: ChunkSeq::new[u64](), hits: 0 }, 1))
}
";

/// The `PREHEADER_HOISTS` functions that must come from Vesper on the
/// optimize path, whose loops read their headers in a preheader.
const PREHEADER_HOIST_FUNCTIONS: [&str; 3] = ["scan", "total", "count_over"];

#[test]
fn vesper_preheader_hoists_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(PREHEADER_HOISTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_OPTIMIZED.with(|n| n.borrow_mut().clear());
        let total = both("preheader_hoists", &checked.world, true);
        let names = EMITTED_OPTIMIZED.with(|n| n.take());
        eprintln!("preheader_hoists: {}; emitted {names:?}", total.summary());
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        for function in PREHEADER_HOIST_FUNCTIONS {
            assert!(
                names.iter().any(|f| f == function),
                "`{function}` was not emitted from Vesper: {names:?}"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `==` and `!=` of structs and enums kept in memory (#3033,
/// `emit_equal`): simpulse's `Ev` match bindings compared, tcp's
/// fieldless `State`, an enum with payloads (each variant's fields
/// compared after the tags), a struct nesting a struct and a `bool`, and
/// text, alone or in an enum's payload, which compares by its bytes on the
/// walk.
const AGG_EQUAL: &str = "
copy struct Ev {
    kind: u64,
    task: u64,
    a: u64,
    b: u64
}
impl Eq for Ev {}
copy enum State {
    Closed,
    Listen,
    Established,
    FinWait1
}
copy enum Shape {
    Dot,
    Line(u64),
    Rect(u64, i64)
}
copy struct Pt {
    x: i64,
    y: u8
}
impl Eq for Pt {}
copy struct Tagged {
    p: Pt,
    w: bool,
    n: u32
}
impl Eq for Tagged {}
fn ev(k: u64, t: u64) -> Ev {
    Ev { kind: k, task: t, a: 1, b: 2 }
}
fn same_ev(x: Ev, y: Ev) -> bool {
    x == y
}
fn first_mismatch(in xs: ChunkSeq[Ev], in ys: ChunkSeq[Ev]) -> u64 {
    let mut i: u64 = 0;
    loop {
        if i >= xs.len() {
            break i;
        }
        let actual = match xs.try_get(i) {
            Option::Some(e) => e,
            Option::None => ev(0, 0),
        };
        let same = match ys.try_get(i) {
            Option::Some(e) => e == actual,
            Option::None => false,
        };
        if !same {
            break i;
        }
        i = wrapping_add(i, 1);
    }
}
fn open(s: State) -> bool {
    !(s == State::Established || s == State::FinWait1) || s != State::Closed
}
fn same_shape(x: Shape, y: Shape) -> bool {
    x == y
}
fn differ(x: Tagged, y: Tagged) -> bool {
    x != y
}
fn same_text(in a: Str, in b: Str) -> bool {
    a == b
}
enum Tok {
    Word(String),
    Num(u64)
}
fn same_tok(sink x: Tok, sink y: Tok) -> bool {
    x == y
}
fn main() -> u64 {
    let mut xs: ChunkSeq[Ev] = ChunkSeq::new[Ev]();
    xs.push(ev(1, 2));
    xs.push(ev(3, 4));
    let mut ys: ChunkSeq[Ev] = ChunkSeq::new[Ev]();
    ys.push(ev(1, 2));
    ys.push(ev(3, 5));
    let mut n = first_mismatch(in xs, in ys);
    if same_ev(ev(1, 2), ev(1, 2)) { n = wrapping_add(n, 10); }
    if open(State::Listen) { n = wrapping_add(n, 100); }
    if same_shape(Shape::Rect(1, -2), Shape::Rect(1, -2)) { n = wrapping_add(n, 1000); }
    if same_shape(Shape::Line(1), Shape::Dot) { n = wrapping_add(n, 10000); }
    let t = Tagged { p: Pt { x: -1, y: 2 }, w: true, n: 3 };
    let u = Tagged { p: Pt { x: -1, y: 2 }, w: true, n: 4 };
    if differ(t, u) { n = wrapping_add(n, 100000); }
    if same_text(in \"ab\", in \"ab\") { n = wrapping_add(n, 1000000); }
    if same_tok(Tok::Word(\"ab\"), Tok::Word(\"ab\")) { n = wrapping_add(n, 10000000); }
    n
}
";

/// The functions of `AGG_EQUAL` whose `==` or `!=` the body hook must
/// emit from Vesper.
const AGG_EQUAL_FUNCTIONS: [&str; 5] =
    ["same_ev", "first_mismatch", "open", "same_shape", "differ"];

#[test]
fn vesper_aggregate_equality_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(AGG_EQUAL);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("agg_equal", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!(
            "agg_equal: {}; emitted from Vesper: {names:?}",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        for f in AGG_EQUAL_FUNCTIONS {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `try_get` reads matched in place on both sides of an inlined handler's
/// nested graphs: planning a nested graph must not drop the enclosing
/// graph's fused reads (ebpf's `local_value`: a `udiv` after `local_field`'s
/// reads).
const FUSED_READS_AROUND_HANDLER: &str = "
fn udiv(a: u64, b: u64) -> u64 {
    if b == 0 {
        return 0;
    }
    handle Fail[RuntimeError] in {
        a / b
    } with {
        return v => v,
        raise(e, k) => 0,
    }
}
fn word(in s: Slice[u64], i: u64) -> u64 {
    match s.try_get(i) {
        Option::Some(v) => v,
        Option::None => 0,
    }
}
fn around(in s: Slice[u64], a: u64, b: u64) -> u64 {
    let x = word(in s, 0);
    let q = udiv(wrapping_add(a, x), b);
    let y = word(in s, wrapping_add(q, 1));
    let z = word(in s, 2);
    wrapping_add(wrapping_add(x, y), wrapping_add(z, q))
}
fn main() -> u64 {
    let mut w: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for k in [3, 1, 4, 1, 5] { w.push(k); }
    wrapping_add(around(in w.as_slice(), 7, 2), around(in w.as_slice(), 9, 0))
}
";

#[test]
fn vesper_fused_reads_around_handler_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FUSED_READS_AROUND_HANDLER);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let total = both("fused_reads_around_handler", &checked.world, true);
        eprintln!("fused_reads_around_handler: {}", total.summary());
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A partial `u128` `/` inside a `Fail[RuntimeError]` handler (kinetic's
/// `bignum::div128`): the plan tests the divisor and raises
/// `DivisionByZero` before the one wide division, as `check_divisor` does.
const WIDE_PARTIAL_DIVISION: &str = "
fn div128(hi: u64, lo: u64, d: u64) -> u64 {
    let n = wrapping_shl_u128(widen_u128(hi), 64) | widen_u128(lo);
    handle Fail[RuntimeError] in {
        wrapping_u64(n / widen_u128(d))
    } with {
        return v => v,
        raise(e, k) => 7,
    }
}
fn main() -> u64 {
    wrapping_add(div128(3, 5, 9), div128(1, 2, 0))
}
";

#[test]
fn vesper_wide_partial_division_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(WIDE_PARTIAL_DIVISION);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("wide_partial_division", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!(
            "wide_partial_division: {}; emitted from Vesper: {names:?}",
            total.summary()
        );
        assert!(
            names.iter().any(|n| n == "div128"),
            "div128 was not emitted from Vesper ({names:?})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `f32` slice elements (kinetic `ccd::gf32`/`sf32`): an `f32` is the low
/// half of its eight-byte element, so `try_get` and `try_set` load and
/// store it at the word stride.
const F32_SLICE_ELEMENTS: &str = "
fn gf32(in s: Slice[f32], i: u64) -> f32 {
    match s.try_get(i) {
        Option::Some(x) => x,
        Option::None => 0.0,
    }
}
fn sf32(inout s: Slice[f32], i: u64, v: f32) {
    s.try_set(i, v);
}
fn main() -> u64 {
    let mut w: ChunkSeq[f32] = ChunkSeq::new[f32]();
    w.push(1.5);
    w.push(2.5);
    sf32(inout w.as_slice_mut(), 1, 4.0);
    let a = gf32(in w.as_slice(), 0);
    let b = gf32(in w.as_slice(), 1);
    let c = gf32(in w.as_slice(), 9);
    if a + b + c > 5.0 { 1 } else { 0 }
}
";

#[test]
fn vesper_f32_slice_elements_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(F32_SLICE_ELEMENTS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("f32_slice_elements", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!(
            "f32_slice_elements: {}; emitted from Vesper: {names:?}",
            total.summary()
        );
        for f in ["gf32", "sf32"] {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A narrow field projected out of a call's struct result (lint `act_path`,
/// #3985): the walk coerces it once more where it is used, so the Vesper
/// plan does too, with 0 CLIF/object/run differences.
const NARROW_CALL_PROJECT: &str = "
struct Row {
    kind: u8,
    a: u32,
    b: u32,
}
fn row_at(i: u64) -> Row {
    Row { kind: 1, a: 7, b: 9 }
}
fn row_path(first: u64, k: u32) -> u32 {
    row_at(wrapping_add(first, widen_u64(k))).b
}
fn main() -> i64 {
    widen_i64(row_path(3, 4))
}
";

#[test]
fn vesper_narrow_call_result_projections_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(NARROW_CALL_PROJECT);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the narrow call projection program does not build: {e}");
        }
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        EMITTED_OPTIMIZED.with(|n| n.borrow_mut().clear());
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("narrow_call_project", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "narrow_call_project: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let names = EMITTED_NAMES.with(|n| n.take());
        let optimized = EMITTED_OPTIMIZED.with(|n| n.take());
        for list in [&names, &optimized] {
            assert!(
                list.iter().any(|f| f == "row_path"),
                "row_path should come from Vesper: {list:?}"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `Isa::supported` of every profile (resonance `ramp_tick`, #3985): the
/// body hook plans the operation as the module's answer, with 0
/// CLIF/object/run differences.
const ISA_SUPPORTED_PROFILES: &str = "
fn pick(lanes: u64) -> u64 {
    if lanes == 8 {
        if Isa::supported[Avx2]() {
            return 80;
        }
    }
    if Isa::supported[Baseline128]() {
        return 40;
    }
    if Isa::supported[Avx512]() {
        return 50;
    }
    if Isa::supported[Sve2]() {
        return 60;
    }
    if Isa::supported[Rvv1]() {
        return 70;
    }
    0
}
fn main() -> u64 {
    wrapping_add(pick(8), pick(4))
}
";

#[test]
fn vesper_isa_supported_bodies_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(ISA_SUPPORTED_PROFILES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the Isa::supported program does not build: {e}");
        }
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        EMITTED_OPTIMIZED.with(|n| n.borrow_mut().clear());
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("isa_supported", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "isa_supported: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let names = EMITTED_NAMES.with(|n| n.take());
        let optimized = EMITTED_OPTIMIZED.with(|n| n.take());
        for list in [&names, &optimized] {
            assert!(
                list.iter().any(|f| f == "pick"),
                "pick should come from Vesper: {list:?}"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A `Fail` handler whose result is a struct (silicon `m_add_aplic`,
/// #3985): the exit and join carry the result's address, and the handler's
/// functions come from Vesper.
const PRODUCT_HANDLERS: &str = "
enum Fault {
    Left,
    Right,
}
copy struct Lifted {
    ok: bool,
    v: u64,
    e: Fault,
}
fn bump(x: u8) -> u8 eff [Fail[ArithOverflow]] {
    x + 200
}
fn lift(x: u8) -> Lifted {
    let r: Lifted = handle Fail[ArithOverflow] in {
        Lifted { ok: true, v: widen_u64(bump(x)), e: Fault::Left }
    } with {
        return v => v,
        raise(_, _) => Lifted { ok: false, v: 0, e: Fault::Right },
    };
    r
}
fn unwrap(l: Lifted) -> u64 {
    if l.ok { l.v } else { 99 }
}
fn main() -> u64 {
    wrapping_add(unwrap(lift(10)), unwrap(lift(100)))
}
";

#[test]
fn vesper_product_fail_handlers_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(PRODUCT_HANDLERS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("product_handlers", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("product_handlers: {}; emitted {names:?}", total.summary());
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        assert!(
            names.iter().any(|f| f == "lift"),
            "lift should come from Vesper: {names:?}"
        );
        // The optimized CLIF differs from the walk's only by unused zero-size
        // stack slots (the hook builds the handler's struct in storage that
        // the optimizer then forwards; the walk keeps words): the objects and
        // the runs are identical.
        assert!(
            total.objects.is_empty() && total.runs.is_empty() && total.failures.is_empty(),
            "{}",
            total.summary()
        );
    });
}

/// A fully handled `Fail` handler in a function with sequence drop slots
/// (bench `exact_paired_differences`, #3985): the slots are freed at the
/// exits as without the handler.
const HANDLER_DROPS: &str = "
fn fresh(n: u64) -> ChunkSeq[u64] {
    if n > 1000 {
        return fresh(wrapping_sub(n, 1000));
    }
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(n);
    s.push(wrapping_add(n, 1));
    s
}
fn guarded(n: u64) -> u64 {
    let s = fresh(n);
    let r = handle Fail[ArithOverflow] in {
        n * n * n
    } with {
        return v => v,
        raise(_, _) => 0,
    };
    wrapping_add(r, s.len())
}
fn leaves(n: u64) -> u64 eff [Fail[RuntimeError]] {
    let s = fresh(n);
    let r = handle Fail[ArithOverflow] in {
        wrapping_add(n * n, s[5])
    } with {
        return v => v,
        raise(_, _) => 1,
    };
    wrapping_add(r, s.len())
}
fn main() -> u64 {
    let a = guarded(3);
    let b = guarded(4000000);
    let c = handle Fail[RuntimeError] in { leaves(2) } with { return v => v, raise(_, _) => 7 };
    wrapping_add(wrapping_add(a, b), c)
}
";

#[test]
fn vesper_handlers_with_drop_slots_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(HANDLER_DROPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("handler_drops", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("handler_drops: {}; emitted {names:?}", total.summary());
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        // `leaves` fails out of the function from inside the handler's
        // graph, which frees the function's slots as the walk's
        // `seq_drop_exit(0)` does (#4291).
        assert!(
            names.iter().any(|n| n == "guarded") && names.iter().any(|n| n == "leaves"),
            "guarded and leaves should come from Vesper: {names:?}"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `Box` allocation and patterns (the kit port's recursive tree): `grow`
/// builds `Box::new(sink left)` nodes, `tree_sum` unpacks them.
/// The functions of [`BOX_TREE`] the hook plans.
const BOX_FUNCTIONS: [&str; 4] = ["grow", "unbox", "pair_sum", "boxed_pair"];

const BOX_TREE: &str = "
enum Tree {
    Leaf(u64),
    Node(Box[Tree], Box[Tree])
}
fn grow(depth: u64, at: u64) -> Tree {
    if depth == 0 {
        Tree::Leaf(at)
    } else {
        let left = grow(wrapping_sub(depth, 1), wrapping_mul(at, 2));
        let right = grow(wrapping_sub(depth, 1), wrapping_add(wrapping_mul(at, 2), 1));
        Tree::Node(Box::new(sink left), Box::new(sink right))
    }
}
fn unbox(sink b: Box[u64]) -> u64 {
    match b {
        Box(x) => wrapping_add(x, 1),
    }
}
copy struct Pair {
    lo: u64,
    hi: u64
}
fn pair_sum(sink b: Box[Pair]) -> u64 {
    match b {
        Box(p) => wrapping_add(p.lo, p.hi),
    }
}
fn boxed_pair(x: u64) -> Box[Pair] {
    Box::new(Pair { lo: x, hi: 2 })
}
fn tree_sum(sink t: Tree) -> u64 {
    match t {
        Tree::Leaf(v) => v,
        Tree::Node(l, r) => match l {
            Box(a) => match r {
                Box(b) => wrapping_add(tree_sum(sink a), tree_sum(sink b)),
            },
        },
    }
}
fn main() -> u64 {
    wrapping_add(tree_sum(sink grow(3, 1)), wrapping_add(unbox(sink Box::new(4)), pair_sum(sink boxed_pair(5))))
}
";

#[test]
fn vesper_box_bodies_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(BOX_TREE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("box_tree", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("box_tree: {}; emitted {names:?}", total.summary());
        for f in BOX_FUNCTIONS {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `Box::new` typed `Box[dyn Trait]` of a value whose type needs no drop
/// (#3987): the block holds the vtable address, then the value. Calls
/// through the vtable and drops of the box stay with the walk.
const DYN_BOX_FUNCTIONS: [&str; 1] = ["gain"];

const DYN_BOX: &str = "
trait Proc {
    fn step(inout self, x: i64) -> i64;
}
struct Gain {
    k: i64
}
impl Proc for Gain {
    fn step(inout self, x: i64) -> i64 {
        wrapping_mul(x, self.k)
    }
}
fn gain(k: i64, n: u64) -> Box[dyn Proc] {
    if n == 0 {
        Box::new(Gain { k: k })
    } else {
        gain(k, wrapping_sub(n, 1))
    }
}
trait Get {
    fn get(in self) -> i64;
}
impl Get for i64 {
    fn get(in self) -> i64 {
        self
    }
}
fn scalar(k: i64, n: u64) -> Box[dyn Get] {
    if n == 0 {
        Box::new(k)
    } else {
        scalar(k, wrapping_sub(n, 1))
    }
}
struct Owner {
    b: Box[i64]
}
impl Proc for Owner {
    fn step(inout self, x: i64) -> i64 {
        x
    }
}
fn owner(k: i64, n: u64) -> Box[dyn Proc] {
    if n == 0 {
        Box::new(Owner { b: Box::new(k) })
    } else {
        owner(k, wrapping_sub(n, 1))
    }
}
fn main() -> i64 {
    let s = scalar(7, 1);
    let mut o = owner(2, 1);
    let mut p = gain(3, 2);
    p.step(5)
}
";

#[test]
fn vesper_dyn_box_bodies_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(DYN_BOX);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("dyn_box", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("dyn_box: {}; emitted {names:?}", total.summary());
        for f in DYN_BOX_FUNCTIONS {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `Box::new` typed `Box[dyn Trait]` of a value whose type owns a sequence
/// (#3987): the vtable's word 0 holds `__vesper_dyn_drop_*`, a helper that
/// frees the value's sequence.
const DYN_BOX_DROP_FUNCTIONS: [&str; 1] = ["delay"];

const DYN_BOX_DROP: &str = "
trait Proc {
    fn step(inout self, x: i64) -> i64;
}
struct Delay {
    line: ChunkSeq[i64]
}
impl Proc for Delay {
    fn step(inout self, x: i64) -> i64 {
        x
    }
}
fn delay(n: u64) -> Box[dyn Proc] {
    if n == 0 {
        let mut line = ChunkSeq::new[i64]();
        line.push(1);
        Box::new(Delay { line: line })
    } else {
        delay(wrapping_sub(n, 1))
    }
}
fn main() -> i64 {
    let mut p = delay(2);
    p.step(5)
}
";

#[test]
fn vesper_dyn_box_drop_bodies_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(DYN_BOX_DROP);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("dyn_box_drop", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("dyn_box_drop: {}; emitted {names:?}", total.summary());
        for f in DYN_BOX_DROP_FUNCTIONS {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A struct field projected out of a call's struct result (the warp
/// recovery port's `scan(..).pto`): its words are copied into zeroed
/// storage.
const PROJECT_COPY_FUNCTIONS: [&str; 1] = ["inner_of"];

const PROJECT_COPY: &str = "
copy struct Inner {
    a: u64,
    b: u64
}
copy struct Outer {
    x: u64,
    inner: Inner
}
fn make(n: u64) -> Outer {
    if n == 0 {
        Outer { x: 1, inner: Inner { a: 2, b: 3 } }
    } else {
        make(wrapping_sub(n, 1))
    }
}
fn inner_of(n: u64) -> Inner {
    if n == 0 {
        make(1).inner
    } else {
        inner_of(wrapping_sub(n, 1))
    }
}
fn main() -> u64 {
    let i = inner_of(2);
    wrapping_add(i.a, i.b)
}
";

#[test]
fn vesper_project_copy_bodies_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(PROJECT_COPY);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("project_copy", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("project_copy: {}; emitted {names:?}", total.summary());
        for f in PROJECT_COPY_FUNCTIONS {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// An `inout` borrow of a split local that inlining left unused
/// (codegen-export `read_iface`, #4667): an inlined cursor method reads and
/// advances its `self.pos`, so the cursor splits into its word and the
/// `inout` Read of it lends nothing. The walk still stores the words of that
/// read; so does the Vesper plan, with 0 CLIF/object/run differences.
const INOUT_SPLIT_CURSOR_READ: &str = "
struct Cursor {
    pos: u64,
}
impl Cursor {
    fn word(inout self, in bytes: Slice[u8]) -> u64 {
        let value = wrapping_add(bytes.len(), self.pos);
        self.pos = wrapping_add(self.pos, 8);
        value
    }
}
fn read_cursor(in b: Slice[u8]) -> u64 {
    let mut r = Cursor { pos: 0 };
    let count = r.word(in b);
    let total = r.word(in b);
    wrapping_add(count, total)
}
fn main() -> u64 {
    read_cursor(in \"abcd\".as_bytes())
}
";

#[test]
fn vesper_inout_split_cursor_reads_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(INOUT_SPLIT_CURSOR_READ);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the split cursor program does not build: {e}");
        }
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        EMITTED_OPTIMIZED.with(|n| n.borrow_mut().clear());
        let total = both("inout_split_cursor_read", &checked.world, true);
        eprintln!("inout_split_cursor_read: {}", total.summary());
        let names = EMITTED_NAMES.with(|n| n.take());
        let optimized = EMITTED_OPTIMIZED.with(|n| n.take());
        for list in [&names, &optimized] {
            assert!(
                list.iter().any(|f| f == "read_cursor"),
                "read_cursor should come from Vesper: {list:?}"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `kafka_api::batch_head`'s shape: a `ChunkSeq` result built in a function
/// with `handle Fail` blocks over `inout` cursor helpers, and a wrapper
/// that only forwards to it.
/// Times the handled-head fixture emits `head` from Vesper: optimize on and
/// off, each built to an object and JIT-run.
const HANDLED_HEAD_BUILDS: usize = 4;

const HANDLED_HEAD: &str = "
pub copy enum HeadErr {
    Short,
    Proto(u64),
    Code(i64),
}
fn fail_short() eff [Fail[HeadErr]] {
    Fail::raise(HeadErr::Short);
}
fn read_word(in b: Slice[u8], inout at: u64) -> i64 eff [Fail[HeadErr]] {
    match b.try_read_u32_be(at) {
        Option::Some(x) => {
            at = wrapping_add(at, 4);
            wrapping_i64(widen_u64(x))
        },
        Option::None => {
            fail_short();
            0
        },
    }
}
fn read_byte(in b: Slice[u8], inout at: u64) -> i64 eff [Fail[HeadErr]] {
    match b.try_get(at) {
        Option::Some(x) => {
            at = wrapping_add(at, 1);
            wrapping_i64(widen_u64(x))
        },
        Option::None => {
            fail_short();
            0
        },
    }
}
pub fn head(in b: Slice[u8], at0: u64) -> ChunkSeq[i64] {
    let mut r#out = ChunkSeq::with_capacity[i64](4);
    let mut at: u64 = at0;
    let res = handle Fail[HeadErr] in {
        let _ = read_word(in b, inout at);
        let magic = read_byte(in b, inout at);
        if magic != 2 { 4 } else { 0 }
    } with {
        return x => x,
        raise(e, k) => 3,
    };
    r#out.push(res);
    r#out
}
pub fn head_wrapper(in b: Slice[u8], at0: u64) -> ChunkSeq[i64] {
    head(in b, at0)
}
fn main() -> u64 {
    let mut bytes = ChunkSeq::with_capacity[u8](16);
    for i in 0..16 {
        bytes.push(wrapping_u8(i));
    }
    let a = head_wrapper(in bytes.as_slice(), 0);
    let c = head_wrapper(in bytes.as_slice(), 9);
    wrapping_add(a.len(), c.len())
}
";

#[test]
fn vesper_handled_head_wrapper_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(HANDLED_HEAD);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("handled head", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!(
            "handled head: {}; {} functions emitted from Vesper",
            total.summary(),
            names.len()
        );
        // `head` calls `read_word` and `read_byte` inside its handlers,
        // lending the cursor `at` by the handler's alias of it (`$slotN_at`):
        // it is emitted from Vesper only when those calls resolve their
        // places.
        let heads = names.iter().filter(|f| *f == "head").count();
        assert_eq!(heads, HANDLED_HEAD_BUILDS, "{names:?}");
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A call through the vtable of a `Box[dyn Trait]` receiver (#3987): the
/// slot is loaded from the table at the block's start and called with the
/// value's address, also for a receiver read from a sequence element
/// (`step_at`, `run_from`). A handler-effectful
/// slot stay with the walk.
const DYN_CALL_FUNCTIONS: [&str; 5] = ["apply", "twice", "look", "step_at", "run_from"];

const DYN_CALL: &str = "
trait Proc {
    fn step(inout self, x: i64) -> i64;
    fn peek(in self, x: i64) -> i64;
}
struct Gain {
    k: i64
}
impl Proc for Gain {
    fn step(inout self, x: i64) -> i64 {
        wrapping_mul(x, self.k)
    }
    fn peek(in self, x: i64) -> i64 {
        wrapping_add(x, self.k)
    }
}
struct Bias {
    b: i64
}
impl Proc for Bias {
    fn step(inout self, x: i64) -> i64 {
        wrapping_add(x, self.b)
    }
    fn peek(in self, x: i64) -> i64 {
        wrapping_sub(x, self.b)
    }
}
fn apply(inout p: Box[dyn Proc], x: i64) -> i64 {
    p.step(x)
}
fn look(inout p: Box[dyn Proc], x: i64) -> i64 {
    p.peek(x)
}
fn twice(inout p: Box[dyn Proc], x: i64) -> i64 {
    let y = p.step(x);
    p.step(y)
}
struct Graph {
    procs: ChunkSeq[Box[dyn Proc]],
    runs: u64
}
fn step_at(inout g: Graph, i: u64, v: i64) -> i64 eff [Fail[RuntimeError]] {
    g.procs[i].step(v)
}
fn run_from(inout g: Graph, i: u64, v: i64) -> i64 eff [Fail[RuntimeError]] {
    if i < g.procs.len() {
        let w = g.procs[i].step(v);
        run_from(inout g, wrapping_add(i, 1), w)
    } else {
        v
    }
}
fn main() -> i64 {
    let mut a: Box[dyn Proc] = Box::new(Gain { k: 3 });
    let mut b: Box[dyn Proc] = Box::new(Bias { b: 4 });
    let x = wrapping_add(wrapping_add(apply(inout a, 5), twice(inout b, 1)), look(inout a, 2));
    let mut procs = ChunkSeq::with_capacity[Box[dyn Proc]](2);
    procs.push(Box::new(Gain { k: 2 }));
    procs.push(Box::new(Bias { b: 7 }));
    let mut g = Graph { procs: procs, runs: 0 };
    let y = handle Fail[RuntimeError] in {
        wrapping_add(step_at(inout g, 1, 6), run_from(inout g, 0, 6))
    } with {
        return v => v,
        raise(e, k) => 0
    };
    wrapping_add(x, y)
}
";

#[test]
fn vesper_dyn_call_bodies_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(DYN_CALL);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("dyn_call", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("dyn_call: {}; emitted {names:?}", total.summary());
        for f in DYN_CALL_FUNCTIONS {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A tuple pattern over a call result whose fields are a struct holding a
/// sequence (`(ok, body)`) or two copy structs with one name unused
/// (`(q, _r)`), as `lock_json` and `do_analyze_pairs` write them.
const BIND_FIELDS: &str = "
copy struct W {
    hi: u64,
    lo: u64
}
fn divrem(a: W, d: u64) -> (W, W) {
    (W { hi: a.hi, lo: wrapping_add(a.lo, d) }, W { hi: d, lo: a.lo })
}
fn first_quot(n: u64) -> u64 {
    let mut c = W { hi: 1, lo: n };
    let mut acc: u64 = 0;
    for j in 0..3 {
        let (q, r) = divrem(c, wrapping_add(j, 1));
        c = q;
        acc = wrapping_add(acc, wrapping_add(c.lo, j));
    }
    acc
}
fn read(n: u64) -> (bool, ChunkSeq[u8]) {
    let mut s = ChunkSeq::new[u8]();
    s.push(7);
    (n > 3, s)
}
fn dump(n: u64) -> u64 {
    let (ok, body) = read(n);
    let mut r#out: ChunkSeq[u8] = ChunkSeq::new[u8]();
    if !ok {
        r#out.push(33);
    }
    r#out.extend(in body.as_slice());
    r#out.len()
}
fn main() -> u64 {
    wrapping_add(first_quot(5), wrapping_add(dump(2), dump(9)))
}
";

const BIND_FIELDS_FUNCTIONS: &[&str] = &["first_quot", "dump"];

#[test]
fn vesper_bind_fields_bodies_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(BIND_FIELDS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("bind_fields", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("bind_fields: {}; emitted {names:?}", total.summary());
        for f in BIND_FIELDS_FUNCTIONS {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A callee that borrows a scalar local `inout` and returns a small enum as
/// words in registers (why-marker 11, ignis `graph_plan`): the call, the
/// borrowed local restored, then the words defined. Recursion keeps the
/// calls from being inlined.
const INOUT_ENUM_WORDS: &str = "
enum Step {
    Done,
    Next(u64)
}
fn advance(inout count: u64, x: u64, depth: u64) -> Step {
    count = wrapping_add(count, 1);
    if depth > 0 {
        advance(inout count, x, wrapping_sub(depth, 1))
    } else if x > 100 {
        Step::Done
    } else {
        Step::Next(wrapping_mul(x, 2))
    }
}
fn find(inout count: u64, x: u64) -> Option[u64] {
    count = wrapping_add(count, 2);
    if x > 50 {
        Option::None
    } else if x > 3 {
        Option::Some(wrapping_add(x, count))
    } else {
        find(inout count, wrapping_add(x, 5))
    }
}
fn walk(n: u64) -> u64 {
    let mut count: u64 = 0;
    let first = match advance(inout count, n, 2) {
        Step::Done => 1,
        Step::Next(v) => v,
    };
    let second = match find(inout count, n) {
        Option::Some(v) => v,
        Option::None => 0,
    };
    wrapping_add(wrapping_add(first, second), count)
}
fn main() -> u64 {
    wrapping_add(walk(2), wrapping_add(walk(70), walk(200)))
}
";

const INOUT_ENUM_WORDS_FUNCTIONS: &[&str] = &["walk"];

/// Builds of `walk`: two worlds, each optimized and not. The kept words
/// exist on the optimize path only, so the others were emitted before.
const INOUT_ENUM_WORDS_BUILDS: usize = 4;

#[test]
fn vesper_inout_enum_words_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(INOUT_ENUM_WORDS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("inout_enum_words", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("inout_enum_words: {}; emitted {names:?}", total.summary());
        for f in INOUT_ENUM_WORDS_FUNCTIONS {
            let builds = names.iter().filter(|n| *n == f).count();
            assert!(
                builds >= INOUT_ENUM_WORDS_BUILDS,
                "{f} came from Vesper in {builds} builds ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A `Never` value returned from the tail of an endless `loop` (ignis
/// `topological_order` and the verifier's `condition`): an enum result
/// with and without a payload, a struct through the result pointer and a scalar.
const DEAD_TAILS: &str = "
copy enum Outcome {
    Ordered,
    Cyclic
}

struct Pair {
    a: u64,
    b: u64,
}

fn tail(n: u64) -> Outcome {
    let mut k: u64 = 0;
    loop {
        if k > n {
            return Outcome::Cyclic;
        }
        k = wrapping_add(k, 1);
    }
    Outcome::Cyclic
}

fn tail_option(n: u64, limit: u64) -> Option[u64] {
    if n > 100 {
        return None;
    }
    let mut left = if n < limit {
        match tail_option(wrapping_add(n, 1), limit) {
            Some(v) => v,
            None => return None,
        }
    } else {
        n
    };
    loop {
        if left == 42 { return Some(left); }
        if left > 43 { return None; }
        left = wrapping_add(left, 1);
    }
    Some(left)
}

fn tail_pair(n: u64) -> Pair {
    let mut k: u64 = 0;
    loop {
        if k > n {
            return Pair { a: k, b: n };
        }
        k = wrapping_add(k, 1);
    }
    Pair { a: 0, b: 0 }
}

fn tail_num(n: u64) -> u64 {
    let mut k: u64 = 0;
    loop {
        if k > n {
            return k;
        }
        k = wrapping_add(k, 1);
    }
    7
}

fn main() -> i64 {
    let c = match tail(3) { Outcome::Ordered => 1, Outcome::Cyclic => 2 };
    let p = tail_pair(2);
    let payload = tail_option(3, 11).unwrap_or(0);
    wrapping_i64(wrapping_add(payload, wrapping_add(c, wrapping_add(tail_num(2), wrapping_add(p.a, p.b)))))
}
";

#[test]
fn vesper_dead_tail_returns_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(DEAD_TAILS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        EMITTED_OPTIMIZED.with(|names| names.borrow_mut().clear());
        let total = both("dead_tails", &checked.world, true);
        let optimized = EMITTED_OPTIMIZED.with(|names| names.take());
        assert!(
            optimized.iter().any(|name| name == "tail_option"),
            "{optimized:?}"
        );
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "dead_tails: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let ran = if cross() { 0 } else { 2 };
        assert_eq!((total.worlds, total.ran), (2, ran), "{}", total.summary());
        let min_emitted = if cross() {
            MIN_DEAD_TAILS_EMITTED / 2
        } else {
            MIN_DEAD_TAILS_EMITTED
        };
        assert!(
            emitted >= min_emitted,
            "only {emitted} dead tail functions came from Vesper (expected {min_emitted})"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `DEAD_TAILS`' functions emitted from Vesper on this test's thread, both
/// settings, both comparisons of a JIT-running host.
const MIN_DEAD_TAILS_EMITTED: u64 = 16;

/// Tuple patterns over a call result whose fields are a copy enum
/// (`(decision, reason)`) or a struct holding sequences, enums and a
/// nested struct (`(rebuilt, next)`), as `do_analyze_pairs` and
/// `compile_with_facts_core` write them.
const BIND_AGGREGATES: &str = "
copy enum Verdict {
    Pass,
    Regression,
    Inconclusive
}
struct Inner {
    a: u64,
    b: u64
}
struct Big {
    names: ChunkSeq[u8],
    verdict: Verdict,
    inner: Inner,
    n: u64
}
fn judge(n: u64) -> (Verdict, u64) {
    if n > 5 { (Verdict::Regression, n) } else { (Verdict::Pass, 1) }
}
fn rebuild(sink n: u64) -> (Big, u64) {
    let mut names = ChunkSeq::new[u8]();
    names.push(1);
    (Big { names: names, verdict: Verdict::Inconclusive, inner: Inner { a: n, b: 2 }, n: n }, n)
}
fn first(n: u64) -> u64 {
    let (v, r) = judge(n);
    let k = match v {
        Verdict::Pass => 1,
        Verdict::Regression => 2,
        Verdict::Inconclusive => 3,
    };
    wrapping_add(k, r)
}
fn second(n: u64) -> u64 {
    let (big, next) = rebuild(n);
    wrapping_add(wrapping_add(big.n, big.names.len()), wrapping_add(big.inner.a, next))
}
fn main() -> u64 {
    wrapping_add(wrapping_add(first(3), first(9)), wrapping_add(second(4), second(7)))
}
";

/// `second` also runs through the differential, but its `Big` local owns a
/// sequence, a drop slot the Rust gate keeps on the walk (`seq_slots_plain`),
/// so only Stage 2 plans it.
const BIND_AGGREGATES_FUNCTIONS: &[&str] = &["first"];

#[test]
fn vesper_bind_aggregate_fields_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(BIND_AGGREGATES);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("bind_aggregates", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("bind_aggregates: {}; emitted {names:?}", total.summary());
        for f in BIND_AGGREGATES_FUNCTIONS {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// An `inout` call argument whose callee is inlined leaves a dead `Read`
/// of value 0; the stateless `handle` of the inlined `rem` carries a
/// value-tagged 0 that must not count as a use of it (crucible's
/// `rng_chance`).
const DEAD_LEND_SOURCE: &str = "
pub copy struct Rng {
    word: u64
}
const CHANCE_MAX: u64 = 1023;
fn max_u64() -> u64 {
    0xffffffffffffffff
}
fn inc(x: u64) -> u64 {
    wrapping_add(x, 1)
}
fn rem(a: u64, b: u64) -> u64 {
    if b == 0 {
        return 0;
    }
    handle Fail[RuntimeError] in {
        a % b
    } with {
        return v => v,
        raise(e, k) => 0,
    }
}
pub fn rng_next(inout r: Rng) -> u64 {
    r.word = wrapping_add(r.word, 0x9e3779b97f4a7c15);
    let mut z = r.word;
    z = wrapping_mul(z ^ (z >> 30), 0xbf58476d1ce4e5b9);
    z = wrapping_mul(z ^ (z >> 27), 0x94d049bb133111eb);
    z ^ (z >> 31)
}
pub fn rng_below_inclusive(inout r: Rng, max_inclusive: u64) -> u64 {
    if max_inclusive == max_u64() {
        return rng_next(inout r);
    }
    let bound = inc(max_inclusive);
    let low = wrapping_sub(bound, 1);
    if bound & low == 0 {
        return rng_next(inout r) & low;
    }
    let threshold = rem(wrapping_sub(0, bound), bound);
    loop {
        let value = rng_next(inout r);
        if value >= threshold {
            break rem(value, bound);
        }
    }
}
pub fn rng_chance(inout r: Rng, numerator: u64) -> bool {
    rng_below_inclusive(inout r, CHANCE_MAX) < numerator
}
fn main() -> i64 {
    let mut r = Rng { word: 1 };
    let b = rng_chance(inout r, 5);
    if b { 1 } else { 0 }
}
";

#[test]
fn vesper_dead_inout_lend_beside_a_stateless_handle_is_planned() {
    big_stack(|| {
        let parsed = vesper::parser::parse(DEAD_LEND_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_OPTIMIZED.with(|n| n.borrow_mut().clear());
        let total = both("dead_lend", &checked.world, false);
        assert!(total.is_clean(), "{}", total.summary());
        let optimized = EMITTED_OPTIMIZED.with(|n| n.borrow().clone());
        assert!(
            optimized.iter().any(|n| n == "rng_chance"),
            "rng_chance stayed on the walk: {optimized:?}"
        );
    });
}

/// Every operation of `Atomic[T]` on cells of several widths, signedness and
/// `bool`: `Codegen::atomic_call` planned as `INST_ATOMIC`, the `Result` of a
/// `compare_exchange` written through the call's home or fresh storage.
const ATOMIC_OPS: &str = "
fn mix(acc: u64, v: u64) -> u64 {
    wrapping_add(wrapping_mul(acc, 1099511628211), v)
}
fn word_ops(c: Atomic[u64], acc: u64) -> u64 {
    let a = mix(acc, c.swap(wrapping_u64(77), MemoryOrder::SeqCst));
    let b = mix(a, c.fetch_add(wrapping_u64(5), MemoryOrder::SeqCst));
    let d = mix(b, c.fetch_sub(wrapping_u64(2), MemoryOrder::SeqCst));
    let e = mix(d, c.fetch_and(wrapping_u64(254), MemoryOrder::SeqCst));
    let f = mix(e, c.fetch_or(wrapping_u64(1), MemoryOrder::SeqCst));
    let g = mix(f, c.fetch_xor(wrapping_u64(8), MemoryOrder::SeqCst));
    c.store(wrapping_u64(250), MemoryOrder::Release);
    let h = mix(g, c.load(MemoryOrder::Acquire));
    match c.compare_exchange(wrapping_u64(250), wrapping_u64(3), MemoryOrder::AcqRel, MemoryOrder::Acquire) {
        Result::Ok(p) => mix(h, p),
        Result::Err(p) => mix(h, wrapping_add(p, 1)),
    }
}
fn narrow_ops(c: Atomic[i16], acc: u64) -> u64 {
    let a = mix(acc, wrapping_u64(c.swap(wrapping_i16(-3), MemoryOrder::SeqCst)));
    let b = mix(a, wrapping_u64(c.fetch_add(wrapping_i16(9), MemoryOrder::SeqCst)));
    c.store(wrapping_i16(-40), MemoryOrder::Release);
    let d = mix(b, wrapping_u64(c.load(MemoryOrder::Acquire)));
    match c.compare_exchange(wrapping_i16(-40), wrapping_i16(6), MemoryOrder::AcqRel, MemoryOrder::Acquire) {
        Result::Ok(p) => mix(d, wrapping_u64(p)),
        Result::Err(p) => mix(d, wrapping_add(wrapping_u64(p), 1)),
    }
}
fn byte_ops(c: Atomic[u8], acc: u64) -> u64 {
    let a = mix(acc, wrapping_u64(c.fetch_xor(wrapping_u8(255), MemoryOrder::Relaxed)));
    mix(a, wrapping_u64(c.load(MemoryOrder::Relaxed)))
}
fn flag_ops(f: Atomic[bool]) -> u64 {
    let a = if f.swap(true, MemoryOrder::SeqCst) { 1 } else { 0 };
    f.store(false, MemoryOrder::Release);
    let b = if f.load(MemoryOrder::Acquire) { 2 } else { 0 };
    wrapping_add(a, b)
}
fn main() -> u64 {
    let w: Atomic[u64] = Atomic::new(wrapping_u64(9));
    let n: Atomic[i16] = Atomic::new(wrapping_i16(4));
    let b: Atomic[u8] = Atomic::new(wrapping_u8(7));
    let f: Atomic[bool] = Atomic::new(false);
    let x = word_ops(w, 7);
    let y = narrow_ops(n, x);
    let z = byte_ops(b, y);
    wrapping_add(z, flag_ops(f))
}
";

/// `main` owns its cells, whose drop slots the Rust gate keeps on the walk;
/// the helpers that borrow them are what the differential compares.
const ATOMIC_OPS_FUNCTIONS: &[&str] = &["word_ops", "narrow_ops", "byte_ops", "flag_ops"];

#[test]
fn vesper_atomic_operations_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(ATOMIC_OPS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("atomic_ops", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.take());
        eprintln!("atomic_ops: {}; emitted {names:?}", total.summary());
        for f in ATOMIC_OPS_FUNCTIONS {
            assert!(
                names.iter().any(|n| n == f),
                "{f} was not emitted from Vesper ({names:?})"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A struct holding a sequence built from a failing call inside a handled
/// body (fmt's `gate_once`): the call's result goes to the field home of
/// the handled value, not to zeroed fresh storage.
const HANDLED_FIELD_HOME: &str = "
enum Oops {
    Macro,
    Other,
}
struct Toks {
    items: ChunkSeq[u64],
    n: u64
}
struct Gated {
    t: Toks,
    opaque: bool
}
fn gate(in xs: Slice[u64], opaque: bool) -> Toks eff [Fail[Oops]] {
    if xs.len() == 0 {
        Fail::raise(Oops::Other);
    }
    let mut items = ChunkSeq::new[u64]();
    items.push(xs.len());
    Toks { items: items, n: xs.len() }
}
fn gate_once(in xs: Slice[u64]) -> Gated eff [Fail[Oops]] {
    let g = handle Fail[Oops] in {
        Gated { t: gate(in xs, false), opaque: false }
    } with {
        return v => v,
        raise(e, _) => match e {
            Oops::Macro => Gated { t: Toks { items: ChunkSeq::new[u64](), n: 0 }, opaque: true },
            Oops::Other => Fail::raise(Oops::Other),
        },
    };
    if g.opaque {
        Gated { t: gate(in xs, true), opaque: true }
    } else {
        g
    }
}
fn use_gated(in xs: Slice[u64]) -> u64 eff [Fail[Oops]] {
    let g = gate_once(in xs);
    g.t.n
}
fn main() -> i64 {
    let mut v: ChunkSeq[u64] = ChunkSeq::new[u64]();
    v.push(3);
    handle Fail[Oops] in {
        wrapping_i64(use_gated(in v.as_slice()))
    } with {
        return value => value,
        raise(error, resume) => 7,
    }
}
";

#[test]
fn vesper_handled_field_home_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(HANDLED_FIELD_HOME);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("handled field home", &checked.world, false);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!("handled field home: {}; {emitted} emitted", total.summary());
        assert!(
            emitted >= MIN_HANDLED_FIELD_HOME_EMITTED,
            "only {emitted} handled field home functions came from Vesper"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `HANDLED_FIELD_HOME`'s functions emitted from Vesper, both settings.
const MIN_HANDLED_FIELD_HOME_EMITTED: u64 = 8;

/// Word fields of split locals passed by value to foreign calls
/// (`Cranelift::vcl_ternary(.., x.id, y.id, z.id)` over `Value` locals): the
/// leaf variables are read at the call.
const FFI_SPLIT_SOURCE: &str = "
copy struct Pair {
    lo: u32,
    hi: u64
}
fn pair_of(a: u64, b: u64) -> Pair {
    Pair { lo: wrapping_u32(a), hi: b }
}
fn split_args(a: u64, b: u64) -> u32 eff [Ffi[Probe]] {
    let p = pair_of(a, b);
    let q = pair_of(b, a);
    Probe::probe_sum(p.lo, wrapping_add(p.hi, q.hi));
    Probe::probe_sum(q.lo, p.hi)
}
fn main() -> u64 eff [Ffi[Probe]] {
    widen_u64(split_args(3, 4))
}
";

/// `FFI_SPLIT_SOURCE`'s functions emitted from Vesper, both settings.
const MIN_FFI_SPLIT_EMITTED: u64 = 4;

#[test]
fn vesper_foreign_split_arguments_match() {
    big_stack(|| {
        let (total, emitted) = foreign_bodies(FFI_VSYS, FFI_SPLIT_SOURCE, "ffi_split");
        eprintln!(
            "foreign split arguments: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert!(total.is_clean(), "{}", total.summary());
        assert!(
            emitted >= MIN_FFI_SPLIT_EMITTED,
            "only {emitted} foreign split argument functions came from Vesper"
        );
    });
}

/// Pact's SHA-256 `compress`: a total big-endian word read per input word,
/// then arrays of words (hybrid_pact's one differing function).
const SHA_COMPRESS: &str = "
fn be32(in bytes: Slice[u8], at: u64) -> u32 {
    bytes.try_read_u32_be(at).unwrap_or(0)
}

fn compress(h: [u32; 8], in bytes: Slice[u8], base: u64) -> [u32; 8] {
    let mut w: [u32; 64] = [0; 64];
    for t in 0..16 {
        w[t] = be32(in bytes, wrapping_add(base, wrapping_mul(t, 4)));
    }
    for i in 16..64 {
        let w15 = w[i - 15];
        let w2 = w[i - 2];
        let s0 = rotate_right(w15, 7) ^ rotate_right(w15, 18) ^ (w15 >> 3);
        let s1 = rotate_right(w2, 17) ^ rotate_right(w2, 19) ^ (w2 >> 10);
        w[i] = wrapping_add(wrapping_add(w[i - 16], s0), wrapping_add(w[i - 7], s1));
    }
    [
        wrapping_add(h[0], w[63]),
        wrapping_add(h[1], w[62]),
        wrapping_add(h[2], w[61]),
        wrapping_add(h[3], w[60]),
        wrapping_add(h[4], w[59]),
        wrapping_add(h[5], w[58]),
        wrapping_add(h[6], w[57]),
        wrapping_add(h[7], w[56])
    ]
}

fn main() -> i64 {
    let mut b: ChunkSeq[u8] = ChunkSeq::new[u8]();
    for i in 0..64 {
        b.push(i);
    }
    let h: [u32; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
    let r = compress(h, in b.as_slice(), 0);
    widen_i64(r[0] ^ r[7])
}
";

#[test]
fn vesper_sha_compress_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SHA_COMPRESS);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        let total = both("sha_compress", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "sha_compress: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Function values (#5717): a function named as an argument and called
/// through its parameter, `run(seven)`.
const FN_VALUE_SOURCE: &str = "
fn seven() -> u64 {
    7
}
fn run(f: fn() -> u64) -> u64 {
    f()
}
fn twice(f: fn() -> u64) -> u64 {
    wrapping_add(f(), f())
}
fn outer(f: fn() -> u64) -> u64 {
    run(f)
}
fn double(x: u64) -> u64 {
    wrapping_mul(x, 2)
}
fn apply(f: fn(u64) -> u64, x: u64) -> u64 {
    f(x)
}
fn main() -> u64 {
    wrapping_add(
        wrapping_add(run(seven), twice(seven)),
        wrapping_add(outer(seven), apply(double, 21))
    )
}
";

/// The function of `FN_VALUE_SOURCE` that names a function as an argument.
const FN_VALUE_ENTRY: &str = "main";

#[test]
fn vesper_fn_value_callees_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(FN_VALUE_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let before = EMITTED_HERE.with(std::cell::Cell::get);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("fn_value", &checked.world, true);
        let emitted = EMITTED_HERE.with(std::cell::Cell::get) - before;
        eprintln!(
            "fn_value: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        let names = EMITTED_NAMES.with(|n| n.borrow().clone());
        // `main` names the tag of `seven` and runs `run`'s graph inline: its
        // plan holds the indirect call's dispatch.
        assert!(
            names.iter().any(|n| n == FN_VALUE_ENTRY),
            "{FN_VALUE_ENTRY} should come from Vesper: {names:?}"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A generic callee the walk expands in its caller (#5717): `run` takes a
/// function value, so `main` inlines its instances at `u64` and `bool`, and
/// `twice`'s at `u64`, whose graph inlines `run` at `u64` again.
const GENERIC_INLINE_SOURCE: &str = "
fn seven() -> u64 {
    7
}
fn flag() -> bool {
    true
}
fn run[T: mod copy](f: fn() -> T) -> T {
    f()
}
fn twice[T: mod copy](f: fn() -> T) -> T {
    run(f)
}
fn main() -> u64 {
    let b: bool = run(flag);
    let extra: u64 = if b { 1 } else { 0 };
    wrapping_add(wrapping_add(run(seven), twice(seven)), extra)
}
";

/// The function of `GENERIC_INLINE_SOURCE` that inlines a generic callee.
const GENERIC_INLINE_ENTRY: &str = "main";

#[test]
fn vesper_generic_inline_callees_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(GENERIC_INLINE_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("generic_inline", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.borrow().clone());
        eprintln!("generic_inline: {}; emitted {names:?}", total.summary());
        assert!(
            names.iter().any(|n| n == GENERIC_INLINE_ENTRY),
            "{GENERIC_INLINE_ENTRY} should come from Vesper: {names:?}"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Closures (#5717): a closure literal that captures a word, passed as an
/// argument and called through its parameter, `apply(|x| x * k, 3)`.
const CLOSURE_SOURCE: &str = "
fn apply(f: fn(u64) -> u64, x: u64) -> u64 {
    f(x)
}
fn main() -> u64 {
    let k: u64 = 5;
    apply(|x: u64| wrapping_mul(x, k), 3)
}
";

/// The function of `CLOSURE_SOURCE` that makes a closure.
const CLOSURE_ENTRY: &str = "main";

#[test]
fn vesper_closure_callees_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(CLOSURE_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("closure", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.borrow().clone());
        eprintln!("closure: {}; emitted {names:?}", total.summary());
        assert!(
            names.iter().any(|n| n == CLOSURE_ENTRY),
            "{CLOSURE_ENTRY} should come from Vesper: {names:?}"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A closure whose body calls a function: the request lists the call after
/// the closure's own indirect call, in the closure's graph.
const CLOSURE_BODY_CALL_SOURCE: &str = "
fn bump(x: u64) -> u64 {
    wrapping_add(x, 1)
}
fn apply(f: fn(u64) -> u64, x: u64) -> u64 {
    f(x)
}
fn main() -> u64 {
    let k: u64 = 5;
    apply(|x: u64| wrapping_mul(bump(x), k), 3)
}
";

#[test]
fn vesper_closure_body_calls_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(CLOSURE_BODY_CALL_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("closure_body_calls", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.borrow().clone());
        eprintln!("closure_body_calls: {}; emitted {names:?}", total.summary());
        assert!(
            names.iter().any(|n| n == CLOSURE_ENTRY),
            "{CLOSURE_ENTRY} should come from Vesper: {names:?}"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Closures and function names bound to locals and called in the body's own
/// graph (#6716): the call is a nested site of the request, listed with the
/// calls of the closure it expands.
const LOCAL_CLOSURE_SOURCE: &str = "
fn bump(x: u64) -> u64 {
    wrapping_add(x, 1)
}
fn scaled(x: u64) -> u64 {
    let k: u64 = 3;
    let f = |v: u64| wrapping_mul(bump(v), k);
    f(x)
}
fn named(x: u64) -> u64 {
    let g = bump;
    g(g(x))
}
fn two(x: u64) -> u64 {
    let base: u64 = 7;
    let f = |v: u64| wrapping_add(v, base);
    let h = |a: u64, b: u64| wrapping_add(a, b);
    wrapping_add(f(x), h(x, 2))
}
fn main() -> u64 {
    wrapping_add(scaled(2), wrapping_add(named(1), two(5)))
}
";

#[test]
fn vesper_local_closures_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(LOCAL_CLOSURE_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("local_closures", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.borrow().clone());
        eprintln!("local_closures: {}; emitted {names:?}", total.summary());
        for function in ["scaled", "named", "two", "main"] {
            assert!(
                names.iter().any(|n| n == function),
                "{function} should come from Vesper: {names:?}"
            );
        }
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A function that returns a closure, expanded in its caller (#6716): the
/// closure's capture is the callee's own parameter.
const RETURNED_CLOSURE_SOURCE: &str = "
fn make(sink a: i64) -> fn @copy(i64) -> i64 {
    |v| wrapping_add(v, a)
}
fn main() -> i64 {
    let f = make(3);
    f(41)
}
";

#[test]
fn vesper_returned_closures_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(RETURNED_CLOSURE_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("returned_closures", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.borrow().clone());
        eprintln!("returned_closures: {}; emitted {names:?}", total.summary());
        assert!(
            names.iter().any(|n| n == "main"),
            "main should come from Vesper: {names:?}"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A function value taken `sink` by an inlined callee has an empty home slot
/// (`function_variance.ves`, #6716).
const SINK_FUNCTION_SOURCE: &str = "
fn plain() {}
fn accept(sink callback: fn() eff [Fail[i64]]) {}
fn main() {
    accept(plain);
}
";

#[test]
fn vesper_sink_function_param_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SINK_FUNCTION_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let total = both("sink_function", &checked.world, true);
        assert!(total.is_clean(), "{}", total.summary());
    });
}

const TWO_CREATIONS_SOURCE: &str = "
fn offset(sink amount: i64) -> fn @copy(i64) -> i64 {
    |value| wrapping_add(value, amount)
}
fn main() -> i64 {
    let a = offset(20);
    let b = offset(3);
    wrapping_add(a(1), b(2))
}
";

#[test]
fn vesper_two_creations_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(TWO_CREATIONS_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let total = both("two_creations", &checked.world, true);
        assert!(total.is_clean(), "{}", total.summary());
    });
}

const WRAPPED_SOURCE: &str = "
fn offset(sink amount: i64) -> fn @copy(i64) -> i64 {
    |value| wrapping_add(value, amount)
}
fn wrap(sink inner: fn @copy(i64) -> i64) -> fn @copy(i64) -> i64 {
    |value| inner(value)
}
fn main() -> i64 {
    let t = wrap(offset(20));
    t(2)
}
";

#[test]
fn vesper_wrapped_closure_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(WRAPPED_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let total = both("wrapped", &checked.world, true);
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// The fixtures that take or return function values, which the hook plans
/// since a callee that returns a closure or takes a `sink` function is
/// expanded in its caller (#6716). The whole-corpus test samples them thinly.
const FUNCTION_FIXTURES: [&str; 12] = [
    "tests/fixtures/contextual_eff.ves",
    "tests/fixtures/self_host_check/function_value.ves",
    "tests/fixtures/self_host_check/function_linear_drop.ves",
    "tests/fixtures/self_host_check/callee_affine_in_arg.ves",
    "tests/fixtures/self_host_check/function_variance.ves",
    "tests/fixtures/self_host_check/callee_linear_in_arg_once.ves",
    "tests/fixtures/native_handlers/returned_closures.ves",
    "tests/fixtures/native_handlers/runtime_closures.ves",
    "tests/fixtures/native_handlers/widened_function_value.ves",
    "tests/fixtures/capability_effects/accept/closures.ves",
    "tests/fixtures/lean_extract/recursive_values.ves",
    "tests/fixtures/tensor_types/values.ves",
];

#[test]
fn vesper_function_value_fixtures_match() {
    big_stack(|| {
        let mut total = Diff::default();
        for path in FUNCTION_FIXTURES {
            let src = std::fs::read_to_string(check_harness::repo().join(path))
                .unwrap_or_else(|e| panic!("read {path}: {e}"));
            let parsed = vesper::parser::parse(&src);
            if !parsed.diagnostics.is_empty() {
                continue;
            }
            let checked = vesper::check::check(&parsed.module);
            if !checked.diagnostics.is_empty() || !checked.world.functions.contains_key("main") {
                continue;
            }
            total.add(both(path, &checked.world, true));
        }
        assert!(total.worlds > 0, "no fixture compiled");
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A closure that captures function values, called through them (#6716): the
/// captured `first` and `second` are tags, each bound to the closure `offset`
/// returned (made twice, so each call picks its creation's capture).
const COMPOSED_CLOSURE_SOURCE: &str = "
fn offset(sink amount: i64) -> fn @copy(i64) -> i64 {
    |value| wrapping_add(value, amount)
}
fn compose(
    sink first: fn @copy(i64) -> i64,
    sink second: fn @copy(i64) -> i64,
) -> fn @copy(i64) -> i64 {
    |value| first(second(value))
}
fn main() -> i64 {
    let transform = compose(offset(20), offset(3));
    transform(2)
}
";

#[test]
fn vesper_composed_closures_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(COMPOSED_CLOSURE_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("composed_closures", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.borrow().clone());
        eprintln!("composed_closures: {}; emitted {names:?}", total.summary());
        assert!(
            names.iter().any(|n| n == "main"),
            "main should come from Vesper: {names:?}"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `examples/closures.ves`: checked arithmetic in the closures, which raise to
/// the handler around the call (#6716).
#[test]
fn vesper_examples_closures_match() {
    big_stack(|| {
        let src = std::fs::read_to_string(check_harness::repo().join("examples/closures.ves"))
            .expect("read examples/closures.ves");
        let parsed = vesper::parser::parse(&src);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("examples_closures", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.borrow().clone());
        eprintln!("examples_closures: {}; emitted {names:?}", total.summary());
        assert!(
            names.iter().any(|n| n == "main"),
            "main should come from Vesper: {names:?}"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// A `Never` local, as the `guard` sugar binds (`let rejected: Never`, lowered
/// by Stage 2 since #5844), is a register: `first` is planned from Vesper.
const GUARD_NEVER_SOURCE: &str = "
fn first(o: Option[u64]) -> u64 {
    match o {
        Option::Some(x) => x,
        Option::None => {
            let rejected: Never = return 0;
            rejected
        },
    }
}
fn main() -> u64 {
    first(Option::Some(5))
}
";

#[test]
fn vesper_guard_never_local_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(GUARD_NEVER_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("guard_never", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.borrow().clone());
        eprintln!("guard_never: {}; emitted {names:?}", total.summary());
        assert!(
            names.iter().any(|n| n == "first"),
            "`first` should come from Vesper: {names:?}"
        );
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// Two and three `let ... else` guards bind several `Never` locals in one
/// function. The hook homes each in a word slot, zeroed, like the walk does,
/// so the SSA builder's removed values are numbered alike (#5903).
const TWO_GUARDS_SOURCE: &str = "
fn first_two(o: Option[u64], p: Option[u64]) -> u64 {
    let Option::Some(a) = o else { return 1; };
    let Option::Some(b) = p else { return 1; };
    wrapping_add(a, b)
}
fn main() -> u64 {
    first_two(Option::Some(5), Option::Some(6))
}
";

const THREE_GUARDS_SOURCE: &str = "
fn first_three(o: Option[u64], p: Option[u64], q: Option[u64]) -> u64 {
    let Option::Some(a) = o else { return 1; };
    let Option::Some(b) = p else { return 2; };
    let Option::Some(c) = q else { return 3; };
    wrapping_add(wrapping_add(a, b), c)
}
fn main() -> u64 {
    first_three(Option::Some(5), Option::Some(6), Option::Some(7))
}
";

#[test]
fn vesper_two_guard_never_locals_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(TWO_GUARDS_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let total = both("two_guards", &checked.world, true);
        assert!(total.is_clean(), "{}", total.summary());
    });
}

#[test]
fn vesper_three_guard_never_locals_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(THREE_GUARDS_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let total = both("three_guards", &checked.world, true);
        assert!(total.is_clean(), "{}", total.summary());
    });
}

#[test]
fn vesper_examples_projections_matches() {
    big_stack(|| {
        let src = std::fs::read_to_string(check_harness::repo().join("examples/projections.ves"))
            .expect("read examples/projections.ves");
        let parsed = vesper::parser::parse(&src);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let total = both("examples_projections", &checked.world, true);
        assert!(total.is_clean(), "{}", total.summary());
    });
}

const INOUT_PROJ_SOURCE: &str = "
struct Sub {
    x: i64,
    y: i64,
}
struct Pair {
    a: i64,
    sub: Sub,
}
fn add_sub(inout s: Sub, x: i64) -> i64 {
    s.x = wrapping_add(s.x, x);
    wrapping_add(s.x, s.y)
}
fn add_pair(inout p: Pair, v: i64) -> i64 {
    p.a = wrapping_add(p.a, v);
    wrapping_add(p.a, p.sub.y)
}
fn main() -> i64 {
    let mut p = Pair { a: 10, sub: Sub { x: 20, y: 30 } };
    let r1 = add_sub(inout p.sub, p.a);
    let r2 = add_pair(inout p, p.sub.x);
    wrapping_add(r1, r2)
}
";

#[test]
fn vesper_inout_projection_call_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(INOUT_PROJ_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let total = both("inout_proj", &checked.world, true);
        assert!(total.is_clean(), "{}", total.summary());
    });
}

const SATURATING_MUL_SOURCE: &str = "
fn mul_u8(a: u8, b: u8) -> u8 { a *| b }
fn mul_i32(a: i32, b: i32) -> i32 { a *| b }
fn mul_u64(a: u64, b: u64) -> u64 { a *| b }
fn mul_i64(a: i64, b: i64) -> i64 { a *| b }
fn mul_u128(a: u128, b: u128) -> u128 { a *| b }
fn mul_i128(a: i128, b: i128) -> i128 { a *| b }
fn main() -> i64 {
    let x = mul_u8(20, 20);
    let y = mul_i32(100000, 100000);
    let z = mul_u64(10000000000, 10000000000);
    let w = mul_u128(1, 2);
    let v = mul_i128(-1, 2);
    if x == 255 && y == 2147483647 && z == 18446744073709551615 && w == 2 && v == -2 {
        mul_i64(10000000000, 10000000000)
    } else {
        0
    }
}
";

#[test]
fn vesper_saturating_multiply_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SATURATING_MUL_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let total = both("saturating_mul", &checked.world, true);
        assert!(total.is_clean(), "{}", total.summary());
    });
}

const BODY_COST_STEP_MULTIPLIER: usize = 4;
const BODY_COST_WORKLOAD: &str = "codegen-body";
const BODY_COST_ENTRY: &str = "main";

#[test]
#[ignore = "timing; CHECK_HARNESS_SPEED=1"]
fn body_cost() {
    if !check_harness::speed() {
        return;
    }
    big_stack(|| {
        let hooks = hooks();
        let all_worlds: Vec<&vesper::check::World> = check_harness::corpus()
            .iter()
            .filter(|c| c.world.functions.contains_key(BODY_COST_ENTRY))
            .step_by(step() * BODY_COST_STEP_MULTIPLIER)
            .map(|c| &c.world)
            .collect();
        if let Some(first) = all_worlds.first() {
            codegen_swap::with_hooks(hooks, || {
                PLAN.with(|p| *p.borrow_mut() = None);
                let _ = build(first, BODY_COST_ENTRY, true);
            });
        }
        eprintln!("body_cost: {} worlds", all_worlds.len());
        check_harness::abba(
            BODY_COST_WORKLOAD,
            &mut || {
                check_harness::time(|| {
                    for w in &all_worlds {
                        let _ = std::hint::black_box(build(w, BODY_COST_ENTRY, true));
                    }
                })
            },
            &mut || {
                check_harness::time(|| {
                    codegen_swap::with_hooks(hooks, || {
                        for w in &all_worlds {
                            PLAN.with(|p| *p.borrow_mut() = None);
                            let _ = std::hint::black_box(build(w, BODY_COST_ENTRY, true));
                        }
                    });
                })
            },
        );
    });
}

/// `mul_wide` (`integer_widths`): destructured, whole, in a loop, and more
/// calls in one function than the IR inliner expands, so the later ones reach
/// the body hook (`INST_MUL_WIDE`, #6703) in both the optimized and the flat
/// build.
const SCALARS_MUL_WIDE: &str = "
// `mul_wide(a, b)`, the reserved 64x64 -> 128-bit product, as `(low, high)`:
// destructured, kept whole, returned, and used inside a loop.
fn product(a: u64, b: u64) -> u64 {
    let (lo, hi) = mul_wide(a, b);
    wrapping_add(lo, wrapping_mul(hi, 3))
}

fn whole(a: u64, b: u64) -> (u64, u64) {
    mul_wide(a, b)
}

fn parse(digits: Slice[u8]) -> Option[u64] {
    let mut v: u64 = 0;
    let mut i: u64 = 0;
    loop {
        if i >= digits.len() {
            break;
        }
        let byte = match digits.try_get(i) {
            Option::Some(b) => b,
            Option::None => 48,
        };
        let d = wrapping_sub(widen_u64(byte), 48);
        let (lo, hi) = mul_wide(v, 10);
        if hi != 0 || d > wrapping_sub(18446744073709551615, lo) {
            return Option::None;
        }
        v = wrapping_add(lo, d);
        i = wrapping_add(i, 1);
    }
    Option::Some(v)
}

fn main() -> u64 {
    let (lo, hi) = whole(18446744073709551615, 18446744073709551615);
    let text = \"18446744073709551615\".as_bytes();
    let parsed = match parse(text) {
        Option::Some(v) => v,
        Option::None => 0,
    };
    wrapping_add(
        wrapping_add(
            wrapping_add(product(1234567890123, 98765432109), wrapping_add(lo, hi)),
            parsed
        ),
        chain(0x9e3779b97f4a7c15, 0xc2b2ae3d27d4eb4f)
    )
}
// More `mul_wide` calls in one function than the IR inliner expands (its
// per-caller growth cap): the later ones reach the body hook as calls.
fn chain(a: u64, b: u64) -> u64 {
    let mut acc = a;
    let (lo0, hi0) = mul_wide(acc, wrapping_add(b, 0));
    acc = wrapping_add(lo0, hi0);
    let (lo1, hi1) = mul_wide(acc, wrapping_add(b, 1));
    acc = wrapping_add(lo1, hi1);
    let (lo2, hi2) = mul_wide(acc, wrapping_add(b, 2));
    acc = wrapping_add(lo2, hi2);
    let (lo3, hi3) = mul_wide(acc, wrapping_add(b, 3));
    acc = wrapping_add(lo3, hi3);
    let (lo4, hi4) = mul_wide(acc, wrapping_add(b, 4));
    acc = wrapping_add(lo4, hi4);
    let (lo5, hi5) = mul_wide(acc, wrapping_add(b, 5));
    acc = wrapping_add(lo5, hi5);
    let (lo6, hi6) = mul_wide(acc, wrapping_add(b, 6));
    acc = wrapping_add(lo6, hi6);
    let (lo7, hi7) = mul_wide(acc, wrapping_add(b, 7));
    acc = wrapping_add(lo7, hi7);
    let (lo8, hi8) = mul_wide(acc, wrapping_add(b, 8));
    acc = wrapping_add(lo8, hi8);
    let (lo9, hi9) = mul_wide(acc, wrapping_add(b, 9));
    acc = wrapping_add(lo9, hi9);
    let (lo10, hi10) = mul_wide(acc, wrapping_add(b, 10));
    acc = wrapping_add(lo10, hi10);
    let (lo11, hi11) = mul_wide(acc, wrapping_add(b, 11));
    acc = wrapping_add(lo11, hi11);
    let (lo12, hi12) = mul_wide(acc, wrapping_add(b, 12));
    acc = wrapping_add(lo12, hi12);
    let (lo13, hi13) = mul_wide(acc, wrapping_add(b, 13));
    acc = wrapping_add(lo13, hi13);
    let (lo14, hi14) = mul_wide(acc, wrapping_add(b, 14));
    acc = wrapping_add(lo14, hi14);
    let (lo15, hi15) = mul_wide(acc, wrapping_add(b, 15));
    acc = wrapping_add(lo15, hi15);
    let (lo16, hi16) = mul_wide(acc, wrapping_add(b, 16));
    acc = wrapping_add(lo16, hi16);
    let (lo17, hi17) = mul_wide(acc, wrapping_add(b, 17));
    acc = wrapping_add(lo17, hi17);
    let (lo18, hi18) = mul_wide(acc, wrapping_add(b, 18));
    acc = wrapping_add(lo18, hi18);
    let (lo19, hi19) = mul_wide(acc, wrapping_add(b, 19));
    acc = wrapping_add(lo19, hi19);
    let (lo20, hi20) = mul_wide(acc, wrapping_add(b, 20));
    acc = wrapping_add(lo20, hi20);
    let (lo21, hi21) = mul_wide(acc, wrapping_add(b, 21));
    acc = wrapping_add(lo21, hi21);
    let (lo22, hi22) = mul_wide(acc, wrapping_add(b, 22));
    acc = wrapping_add(lo22, hi22);
    let (lo23, hi23) = mul_wide(acc, wrapping_add(b, 23));
    acc = wrapping_add(lo23, hi23);
    let (lo24, hi24) = mul_wide(acc, wrapping_add(b, 24));
    acc = wrapping_add(lo24, hi24);
    let (lo25, hi25) = mul_wide(acc, wrapping_add(b, 25));
    acc = wrapping_add(lo25, hi25);
    let (lo26, hi26) = mul_wide(acc, wrapping_add(b, 26));
    acc = wrapping_add(lo26, hi26);
    let (lo27, hi27) = mul_wide(acc, wrapping_add(b, 27));
    acc = wrapping_add(lo27, hi27);
    let (lo28, hi28) = mul_wide(acc, wrapping_add(b, 28));
    acc = wrapping_add(lo28, hi28);
    let (lo29, hi29) = mul_wide(acc, wrapping_add(b, 29));
    acc = wrapping_add(lo29, hi29);
    let (lo30, hi30) = mul_wide(acc, wrapping_add(b, 30));
    acc = wrapping_add(lo30, hi30);
    let (lo31, hi31) = mul_wide(acc, wrapping_add(b, 31));
    acc = wrapping_add(lo31, hi31);
    let (lo32, hi32) = mul_wide(acc, wrapping_add(b, 32));
    acc = wrapping_add(lo32, hi32);
    let (lo33, hi33) = mul_wide(acc, wrapping_add(b, 33));
    acc = wrapping_add(lo33, hi33);
    let (lo34, hi34) = mul_wide(acc, wrapping_add(b, 34));
    acc = wrapping_add(lo34, hi34);
    let (lo35, hi35) = mul_wide(acc, wrapping_add(b, 35));
    acc = wrapping_add(lo35, hi35);
    let (lo36, hi36) = mul_wide(acc, wrapping_add(b, 36));
    acc = wrapping_add(lo36, hi36);
    let (lo37, hi37) = mul_wide(acc, wrapping_add(b, 37));
    acc = wrapping_add(lo37, hi37);
    let (lo38, hi38) = mul_wide(acc, wrapping_add(b, 38));
    acc = wrapping_add(lo38, hi38);
    let (lo39, hi39) = mul_wide(acc, wrapping_add(b, 39));
    acc = wrapping_add(lo39, hi39);
    let (lo40, hi40) = mul_wide(acc, wrapping_add(b, 40));
    acc = wrapping_add(lo40, hi40);
    let (lo41, hi41) = mul_wide(acc, wrapping_add(b, 41));
    acc = wrapping_add(lo41, hi41);
    let (lo42, hi42) = mul_wide(acc, wrapping_add(b, 42));
    acc = wrapping_add(lo42, hi42);
    let (lo43, hi43) = mul_wide(acc, wrapping_add(b, 43));
    acc = wrapping_add(lo43, hi43);
    let (lo44, hi44) = mul_wide(acc, wrapping_add(b, 44));
    acc = wrapping_add(lo44, hi44);
    let (lo45, hi45) = mul_wide(acc, wrapping_add(b, 45));
    acc = wrapping_add(lo45, hi45);
    let (lo46, hi46) = mul_wide(acc, wrapping_add(b, 46));
    acc = wrapping_add(lo46, hi46);
    let (lo47, hi47) = mul_wide(acc, wrapping_add(b, 47));
    acc = wrapping_add(lo47, hi47);
    let (lo48, hi48) = mul_wide(acc, wrapping_add(b, 48));
    acc = wrapping_add(lo48, hi48);
    let (lo49, hi49) = mul_wide(acc, wrapping_add(b, 49));
    acc = wrapping_add(lo49, hi49);
    let (lo50, hi50) = mul_wide(acc, wrapping_add(b, 50));
    acc = wrapping_add(lo50, hi50);
    let (lo51, hi51) = mul_wide(acc, wrapping_add(b, 51));
    acc = wrapping_add(lo51, hi51);
    let (lo52, hi52) = mul_wide(acc, wrapping_add(b, 52));
    acc = wrapping_add(lo52, hi52);
    let (lo53, hi53) = mul_wide(acc, wrapping_add(b, 53));
    acc = wrapping_add(lo53, hi53);
    let (lo54, hi54) = mul_wide(acc, wrapping_add(b, 54));
    acc = wrapping_add(lo54, hi54);
    let (lo55, hi55) = mul_wide(acc, wrapping_add(b, 55));
    acc = wrapping_add(lo55, hi55);
    let (lo56, hi56) = mul_wide(acc, wrapping_add(b, 56));
    acc = wrapping_add(lo56, hi56);
    let (lo57, hi57) = mul_wide(acc, wrapping_add(b, 57));
    acc = wrapping_add(lo57, hi57);
    let (lo58, hi58) = mul_wide(acc, wrapping_add(b, 58));
    acc = wrapping_add(lo58, hi58);
    let (lo59, hi59) = mul_wide(acc, wrapping_add(b, 59));
    acc = wrapping_add(lo59, hi59);
    let (lo60, hi60) = mul_wide(acc, wrapping_add(b, 60));
    acc = wrapping_add(lo60, hi60);
    let (lo61, hi61) = mul_wide(acc, wrapping_add(b, 61));
    acc = wrapping_add(lo61, hi61);
    let (lo62, hi62) = mul_wide(acc, wrapping_add(b, 62));
    acc = wrapping_add(lo62, hi62);
    let (lo63, hi63) = mul_wide(acc, wrapping_add(b, 63));
    acc = wrapping_add(lo63, hi63);
    let (lo64, hi64) = mul_wide(acc, wrapping_add(b, 64));
    acc = wrapping_add(lo64, hi64);
    let (lo65, hi65) = mul_wide(acc, wrapping_add(b, 65));
    acc = wrapping_add(lo65, hi65);
    let (lo66, hi66) = mul_wide(acc, wrapping_add(b, 66));
    acc = wrapping_add(lo66, hi66);
    let (lo67, hi67) = mul_wide(acc, wrapping_add(b, 67));
    acc = wrapping_add(lo67, hi67);
    let (lo68, hi68) = mul_wide(acc, wrapping_add(b, 68));
    acc = wrapping_add(lo68, hi68);
    let (lo69, hi69) = mul_wide(acc, wrapping_add(b, 69));
    acc = wrapping_add(lo69, hi69);
    let (lo70, hi70) = mul_wide(acc, wrapping_add(b, 70));
    acc = wrapping_add(lo70, hi70);
    let (lo71, hi71) = mul_wide(acc, wrapping_add(b, 71));
    acc = wrapping_add(lo71, hi71);
    let (lo72, hi72) = mul_wide(acc, wrapping_add(b, 72));
    acc = wrapping_add(lo72, hi72);
    let (lo73, hi73) = mul_wide(acc, wrapping_add(b, 73));
    acc = wrapping_add(lo73, hi73);
    let (lo74, hi74) = mul_wide(acc, wrapping_add(b, 74));
    acc = wrapping_add(lo74, hi74);
    let (lo75, hi75) = mul_wide(acc, wrapping_add(b, 75));
    acc = wrapping_add(lo75, hi75);
    let (lo76, hi76) = mul_wide(acc, wrapping_add(b, 76));
    acc = wrapping_add(lo76, hi76);
    let (lo77, hi77) = mul_wide(acc, wrapping_add(b, 77));
    acc = wrapping_add(lo77, hi77);
    let (lo78, hi78) = mul_wide(acc, wrapping_add(b, 78));
    acc = wrapping_add(lo78, hi78);
    let (lo79, hi79) = mul_wide(acc, wrapping_add(b, 79));
    acc = wrapping_add(lo79, hi79);
    let (lo80, hi80) = mul_wide(acc, wrapping_add(b, 80));
    acc = wrapping_add(lo80, hi80);
    let (lo81, hi81) = mul_wide(acc, wrapping_add(b, 81));
    acc = wrapping_add(lo81, hi81);
    let (lo82, hi82) = mul_wide(acc, wrapping_add(b, 82));
    acc = wrapping_add(lo82, hi82);
    let (lo83, hi83) = mul_wide(acc, wrapping_add(b, 83));
    acc = wrapping_add(lo83, hi83);
    let (lo84, hi84) = mul_wide(acc, wrapping_add(b, 84));
    acc = wrapping_add(lo84, hi84);
    let (lo85, hi85) = mul_wide(acc, wrapping_add(b, 85));
    acc = wrapping_add(lo85, hi85);
    let (lo86, hi86) = mul_wide(acc, wrapping_add(b, 86));
    acc = wrapping_add(lo86, hi86);
    let (lo87, hi87) = mul_wide(acc, wrapping_add(b, 87));
    acc = wrapping_add(lo87, hi87);
    let (lo88, hi88) = mul_wide(acc, wrapping_add(b, 88));
    acc = wrapping_add(lo88, hi88);
    let (lo89, hi89) = mul_wide(acc, wrapping_add(b, 89));
    acc = wrapping_add(lo89, hi89);
    let (lo90, hi90) = mul_wide(acc, wrapping_add(b, 90));
    acc = wrapping_add(lo90, hi90);
    let (lo91, hi91) = mul_wide(acc, wrapping_add(b, 91));
    acc = wrapping_add(lo91, hi91);
    let (lo92, hi92) = mul_wide(acc, wrapping_add(b, 92));
    acc = wrapping_add(lo92, hi92);
    let (lo93, hi93) = mul_wide(acc, wrapping_add(b, 93));
    acc = wrapping_add(lo93, hi93);
    let (lo94, hi94) = mul_wide(acc, wrapping_add(b, 94));
    acc = wrapping_add(lo94, hi94);
    let (lo95, hi95) = mul_wide(acc, wrapping_add(b, 95));
    acc = wrapping_add(lo95, hi95);
    let (lo96, hi96) = mul_wide(acc, wrapping_add(b, 96));
    acc = wrapping_add(lo96, hi96);
    let (lo97, hi97) = mul_wide(acc, wrapping_add(b, 97));
    acc = wrapping_add(lo97, hi97);
    let (lo98, hi98) = mul_wide(acc, wrapping_add(b, 98));
    acc = wrapping_add(lo98, hi98);
    let (lo99, hi99) = mul_wide(acc, wrapping_add(b, 99));
    acc = wrapping_add(lo99, hi99);
    acc
}
";

#[test]
fn vesper_mul_wide_matches() {
    big_stack(|| {
        let parsed = vesper::parser::parse(SCALARS_MUL_WIDE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        if let Err(e) = build(&checked.world, "main", true) {
            panic!("the mul_wide program does not build: {e}");
        }
        let before = EMITTED.load(Ordering::Relaxed);
        let total = both("mul_wide", &checked.world, true);
        let emitted = EMITTED.load(Ordering::Relaxed) - before;
        eprintln!(
            "mul_wide: {}; {emitted} functions emitted from Vesper",
            total.summary()
        );
        assert!(emitted > 0, "the body hook never emitted");
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// `parallel_for` in an object (#7144): the prelude's loop is an ordinary
/// instance, called with the data by address and the body as a function
/// value; only the JIT hands the loop to `vesper_parallel_for`.
const PARALLEL_FOR_SOURCE: &str = "
copy struct WorkerData { step: u64, cap: u64 }
fn worker(in data: WorkerData, i: u64) {
    let _ = wrapping_add(wrapping_mul(data.step, i), data.cap);
}
fn scalar_worker(in x: u64, i: u64) {
    let _ = wrapping_add(x, i);
}
fn schedule(n: u64) -> u64 {
    let data = WorkerData { step: wrapping_add(n, 1), cap: n };
    parallel_for(in data, n, worker);
    data.step
}
fn scalar_schedule(n: u64) -> u64 {
    parallel_for(in n, 4, scalar_worker);
    n
}
fn main() -> u64 {
    wrapping_add(schedule(3), scalar_schedule(5))
}
";

#[test]
fn vesper_parallel_for_objects_match() {
    big_stack(|| {
        let parsed = vesper::parser::parse(PARALLEL_FOR_SOURCE);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = vesper::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        EMITTED_NAMES.with(|n| n.borrow_mut().clear());
        let total = both("parallel_for", &checked.world, true);
        let names = EMITTED_NAMES.with(|n| n.borrow().clone());
        eprintln!("parallel_for: {}; emitted {names:?}", total.summary());
        assert!(total.is_clean(), "{}", total.summary());
    });
}

/// The scoped-worker programs (`tests/scoped_workers.rs`), each compared as
/// objects: shared data with a `ChunkSeq` and `Atomic` cells, nested loops,
/// a capability row on the worker, scalar data and a user `parallel_for`.
const PARALLEL_FOR_FIXTURES: &[&str] = &[
    "tests/fixtures/scoped_workers/parallel_sum.ves",
    "tests/vesper/scoped_workers/nested.ves",
    "tests/vesper/scoped_workers/realtime_body.ves",
    "tests/vesper/scoped_workers/scalar_data.ves",
    "tests/vesper/scoped_workers/user_parallel_for.ves",
];

#[test]
fn vesper_parallel_for_fixtures_match() {
    big_stack(|| {
        let repo = check_harness::repo();
        for file in PARALLEL_FOR_FIXTURES {
            let source = std::fs::read_to_string(repo.join(file)).unwrap();
            let parsed = vesper::parser::parse(&source);
            assert!(
                parsed.diagnostics.is_empty(),
                "{file}: {:?}",
                parsed.diagnostics
            );
            let checked = vesper::check::check(&parsed.module);
            assert!(
                checked.diagnostics.is_empty(),
                "{file}: {:?}",
                checked.diagnostics
            );
            EMITTED_NAMES.with(|n| n.borrow_mut().clear());
            let total = both(file, &checked.world, false);
            let names = EMITTED_NAMES.with(|n| n.borrow().clone());
            eprintln!("{file}: {}; emitted {names:?}", total.summary());
            assert!(total.is_clean(), "{file}: {}", total.summary());
        }
    });
}
