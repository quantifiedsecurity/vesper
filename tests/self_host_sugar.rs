//! Self-hosting SH1 lane 14 (#1157) part 4a: `@vesper/sugar`'s rule
//! matcher (packages/vesper-sugar/src/matcher.ves) against
//! `vesper_syntax::sugar_expand`'s (`matcher::match_rule`, through the
//! `match_rule_words` test hook): the same captures, values, extents,
//! refusals and remaining work budget on a rule corpus drawn from the
//! sugar test suites, and on a fuzzed corpus. Part 4b-1: its template
//! skeleton (template.ves, `template::render` before the flow analysis,
//! through the `template_skeleton_words` hook) on the rules of the same
//! suites and on fuzzed templates. Part 4b-4: the rendered template
//! (flow.ves, the flow analysis of `template::render`, through
//! `template_render_words`) on the same corpora. Part 4b-5: exit-aware
//! scope captures (scope.ves, `scope::lower`, through
//! `template_scope_words`) on scope rules over a corpus of callers and a
//! fuzzed corpus. The pattern template hygiene (hygiene.ves,
//! `hygiene::pattern`, through `template_pattern_words`) on pattern rules
//! and on every template corpus above.
use std::path::PathBuf;
use std::sync::OnceLock;
use vesper::{check, native, packages};
use vesper_syntax::{parser, sugar_expand};

const PACKAGE: &str = "packages/vesper-sugar";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

struct Sugar {
    matcher: native::WordFunction,
    batch: native::WordFunction,
    skeleton: native::WordFunction,
    render: native::WordFunction,
    scope: native::WordFunction,
    pattern: native::WordFunction,
    expand: native::WordFunction,
    expand_scoped: native::WordFunction,
}

fn sugar() -> &'static Sugar {
    static F: OnceLock<Sugar> = OnceLock::new();
    F.get_or_init(|| {
        let assembled = packages::load(&root().join(PACKAGE)).unwrap();
        assert!(
            assembled.ok(),
            "{:?} {:?}",
            assembled.diagnostics,
            assembled.manifest_errors
        );
        let checked = check::check(&assembled.module);
        let shown: Vec<_> = checked
            .diagnostics
            .iter()
            .map(|d| assembled.sources.localize(d))
            .collect();
        assert!(checked.diagnostics.is_empty(), "{shown:?}");
        let compile = |entry| {
            native::WordFunction::compile(&checked.world, entry, true)
                .unwrap_or_else(|e| panic!("{entry}: {e}"))
        };
        Sugar {
            matcher: compile("match_rule_words"),
            batch: compile("match_rule_batch"),
            skeleton: compile("template_skeleton_words"),
            render: compile("template_render_words"),
            scope: compile("template_scope_words"),
            pattern: compile("template_pattern_words"),
            expand: compile("sugar_expand_words"),
            expand_scoped: compile("sugar_expand_scoped_words"),
        }
    })
}

const JIT_RUNTIME: vesper_port_abi::SeqRuntime = {
    extern "C" fn new(cap: i64, stride: i64) -> i64 {
        vesper::seq::native_runtime::vesper_seq_new(cap as u64, stride as u64) as i64
    }
    extern "C" fn free(handle: i64) -> i64 {
        vesper::seq::native_runtime::vesper_seq_free(handle as u64) as i64
    }
    vesper_port_abi::SeqRuntime { new, free }
};

fn vesper_match(pattern: &str, invocation: &str, tail: Option<&str>, work: usize) -> Vec<u64> {
    // Native word functions take at most three words: the texts share one
    // string, their lengths one word.
    let text = format!("{pattern}{invocation}{}", tail.unwrap_or(""));
    let lens =
        pattern.len() as u64 | (invocation.len() as u64) << 32 | u64::from(tail.is_some()) << 63;
    let call = vesper_port_abi::HostCall::new()
        .str(&text)
        .word(lens)
        .word(work as u64);
    // SAFETY: the entry takes an `in Str` (passed as the address of its
    // three words) and two `u64` words, and returns a live sequence of the
    // JIT runtime holding `u64`s, which `HostCall` copies and frees.
    unsafe { call.seq(JIT_RUNTIME, |w| sugar().matcher.call(w).unwrap()) }
}

struct Case {
    pattern: String,
    invocation: String,
    tail: Option<String>,
    work: usize,
}

fn compare(c: &Case) -> Option<String> {
    let tail = c.tail.as_deref();
    let rust = sugar_expand::match_rule_words(&c.pattern, &c.invocation, tail, c.work);
    let vesper = vesper_match(&c.pattern, &c.invocation, tail, c.work);
    (rust != vesper).then(|| {
        format!(
            "pattern {:?} invocation {:?} tail {:?} work {}:\n  rust   {:?}\n  vesper {:?}",
            c.pattern, c.invocation, c.tail, c.work, rust, vesper
        )
    })
}

fn check_all(cases: &[Case]) {
    let failures: Vec<_> = cases.iter().filter_map(compare).collect();
    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n{}",
        failures.len(),
        cases.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[path = "common/rust_literals.rs"]
mod rust_literals;
use rust_literals::rust_string_literals;

/// Files whose string literals hold sugar declarations and uses.
const SUGAR_FILES: &[&str] = &[
    "crates/vesper-syntax/tests/sugar_expand.rs",
    "crates/vesper-syntax/tests/sugar_surface.rs",
    "crates/vesper-syntax/src/sugar_expand.rs",
    "src/forge_frontend/sugar.rs",
    "src/packages/sugar.rs",
    "tests/forge_cli.rs",
    "crates/vesper-cli-tests/tests/forge_cli.rs",
    "tests/package_paths.rs",
    "tests/self_host_front_v2.rs",
];

fn significant_start(node: &parser::SyntaxNode) -> usize {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        // Kinds 0-2 are whitespace and comments.
        .find(|t| t.kind().0 > 2)
        .map_or(usize::from(node.text_range().start()), |t| {
            usize::from(t.text_range().start())
        })
}

/// Rule patterns and sugar uses of the sugar sources of the test suites:
/// every pattern against every use of its own source and against a
/// spread of uses from the others, with the rest of the use's source as
/// the block tail.
fn corpus_cases() -> Vec<Case> {
    let mut patterns = vec![];
    let mut uses = vec![];
    for (id, source) in SUGAR_FILES
        .iter()
        .filter_map(|file| std::fs::read_to_string(root().join(file)).ok())
        .flat_map(|text| rust_string_literals(&text))
        .filter(|s| s.contains("rule"))
        .enumerate()
    {
        let Ok(parse) = parser::parse_surface_cst(&source, Default::default(), true) else {
            continue;
        };
        for node in parse.syntax().descendants() {
            let r = node.text_range();
            let (s, e) = (usize::from(r.start()), usize::from(r.end()));
            if node.kind() == parser::SUGAR_PATTERN && e >= s + 2 {
                patterns.push((id, source[s + 1..e - 1].to_owned()));
            } else if matches!(
                node.kind(),
                parser::SUGAR_ITEM
                    | parser::SUGAR_PAT
                    | parser::SUGAR_STMT
                    | parser::SUGAR_EXPR
                    | parser::DOTTED_EXPR
                    | parser::PIPE_EXPR
                    | parser::TAGGED_LITERAL
            ) {
                let s = significant_start(&node);
                uses.push((id, source[s..e].to_owned(), source[e..].to_owned()));
            }
        }
    }
    let mut cases = vec![];
    for (n, (id, p)) in patterns.iter().enumerate() {
        let own = uses.iter().filter(|u| u.0 == *id);
        let spread = (0..8).map(|k| &uses[(n * 7 + k * 13) % uses.len().max(1)]);
        for (_, u, rest) in own.chain(spread.filter(|_| !uses.is_empty())) {
            let tail = p.contains("$..").then(|| rest.clone());
            cases.push(Case {
                pattern: p.clone(),
                invocation: u.clone(),
                tail,
                work: 1 << 20,
            });
        }
    }
    cases
}

/// The matcher's own examples (sugar_expand/matcher.rs tests) and the
/// sorts, repetitions, passing modes, adjacency and refusals around them.
const CASES: &[(&str, &str)] = &[
    (
        "while $cond:expr invariant $ok:expr $b:block",
        "while a < n invariant a <= n { step(); }",
    ),
    (
        "swap inout $a:place with inout $b:place ;",
        "swap inout a[i] with inout s.y;",
    ),
    ("swap inout $x:place ;", "swap inout get();"),
    (
        "swap in $x:place out $y:place sink $z:expr ;",
        "swap in a.b out c[d] sink 3;",
    ),
    (
        "rows { $( [ $( $v:expr ),* ] );* }",
        "rows { []; [f(1,2), 3] }",
    ),
    (
        "rows { $( [ $( $v:expr ),+ ] );+ }",
        "rows { [1]; [2, 3]; [4] }",
    ),
    (
        "$lhs:expr |?> $callee:ident ( $..args:args )",
        "frame |?> decode(x, in s)",
    ),
    ("tag{ x }", "tag { x }"),
    ("tag{ x }", "tag{x}"),
    ("tag\"x\"", "tag\"x\""),
    ("x .+ y", "x . + y"),
    ("x .+ y", "x .+ y"),
    ("$a:expr .<=> $b:expr", "p .<=> q"),
    ("unless $c:expr $body:block", "unless x { g(); }"),
    ("unless $c:expr $body:block", "unless x { g(); };"),
    ("unless $c:expr $body:block ;", "unless x { g(); };"),
    ("ghost twice $e:expr", "ghost twice 3"),
    ("twice $e:expr", "twice f(a, b) + 1"),
    ("n $x:ident", "n y"),
    ("n $x:ident", "n y z"),
    ("n $x:ident", "n 3"),
    ("let2 $p:pat = $e:expr", "let2 (a, b) = pair()"),
    ("let2 $( $p:pat ),* = $e:expr", "let2 a, Some(b), _ = x"),
    ("cast $e:expr as $t:ty", "cast x as Vec[u8]"),
    ("call $f:ident ( $..a:args )", "call f(1, in x, inout y)"),
    ("call $f:ident ( $..a:args )", "call f()"),
    ("pats ( $..ps:pats )", "pats (a, b, _)"),
    ("block $b:block", "block { 1 }"),
    ("block $b:block", "block (1)"),
    ("scoped $s:scope", "scoped { x(); y }"),
    ("defer $b:block $..rest:scope", "defer { tidy(); };"),
    ("each $..body:stmts", "each a(); b();"),
    ("items { $..i:items }", "items { fn a() {} struct B {} }"),
    ("odd $x:wat", "odd 1"),
    ("odd $..x:block", "odd { 1 }"),
    ("odd $..x:place", "odd a.b"),
    ("odd $..x:ident", "odd a"),
    ("bad $x", "bad 1"),
    ("bad $x:", "bad 1"),
    ("bad $x:expr $x:expr", "bad 1 2"),
    ("bad $( $x:expr )", "bad 1"),
    ("bad $( $x:expr ) ,", "bad 1"),
    ("bad $( $x:expr ) , ?", "bad 1"),
    ("bad ( $x:expr", "bad (1"),
    ("bad $x:expr )", "bad 1)"),
    ("bad [ $x:expr )", "bad [1)"),
    ("bad $x:expr", "bad `"),
    ("bad $x:expr", "bad /* open"),
    ("$( $x:expr )* z", "a a a a a a a a a a a a a z"),
    ("$( $( $x:expr ),* );*", "1, 2; ; 3"),
    ("sum $( $x:expr )++", "sum 1 + 2 + 3"),
    ("place $p:place", "place self.a[i].b"),
    ("place $p:place", "place a[]"),
    ("place $p:place", "place a.3"),
    ("e $x:expr ;", "e { a; b };"),
    ("e $x:expr", "e a, b"),
    ("e $x:expr", "e a; b"),
    ("e $..x:stmts", "e a; b"),
    ("pipe $x:expr |> $f:ident", "pipe a |> f"),
    ("$x:expr |> $f:ident ( $..a:args )", "a |> f(_, 2)"),
    ("with $x:expr", "with 1"),
    ("eff $x:expr", "eff 1"),
];

fn work_budgets() -> [usize; 4] {
    [1 << 20, 64, 300, 1500]
}

#[test]
fn matcher_matches_on_the_rule_examples() {
    let mut cases = vec![];
    for &(pattern, invocation) in CASES {
        for work in work_budgets() {
            for tail in [None, Some(" next(); value")] {
                cases.push(Case {
                    pattern: pattern.into(),
                    invocation: invocation.into(),
                    tail: tail.map(str::to_owned),
                    work,
                });
            }
        }
    }
    check_all(&cases);
}

#[test]
fn matcher_matches_on_the_sugar_test_suites() {
    let cases = corpus_cases();
    assert!(cases.len() > 200, "{} corpus cases", cases.len());
    check_all(&cases);
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Fragments the fuzzer splices into patterns and invocations.
const FRAGMENTS: &[&str] = &[
    "$x:expr",
    "$y:ident",
    "$p:place",
    "$b:block",
    "$s:scope",
    "$t:ty",
    "$q:pat",
    "$..a:args",
    "$..ps:pats",
    "$..st:stmts",
    "$..sc:scope",
    "$..it:items",
    "$(",
    ")*",
    ")+",
    "),*",
    ");+",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    ";",
    ",",
    ".",
    "..",
    ".+",
    "|>",
    "|?>",
    "in",
    "inout",
    "out",
    "sink",
    "ghost",
    "a",
    "b",
    "f",
    "1",
    "\"s\"",
    "x.y",
    "a[i]",
    "self",
    "{ }",
    "{ a; }",
    "_",
    "+",
    "<",
    "=>",
    "`",
    "/*",
    "é",
];

fn mutate(rng: &mut Rng, base: &str) -> String {
    let mut words: Vec<String> = base.split(' ').map(str::to_owned).collect();
    for _ in 0..=rng.below(3) {
        let at = rng.below(words.len() + 1);
        match rng.below(4) {
            0 if !words.is_empty() => {
                words.remove(at.min(words.len() - 1));
            }
            1 if !words.is_empty() => {
                let i = at.min(words.len() - 1);
                words[i] = FRAGMENTS[rng.below(FRAGMENTS.len())].to_owned();
            }
            _ => words.insert(at, FRAGMENTS[rng.below(FRAGMENTS.len())].to_owned()),
        }
    }
    let sep = if rng.below(4) == 0 { "" } else { " " };
    words.join(sep)
}

#[test]
fn matcher_matches_on_the_fuzzed_corpus() {
    let rounds: usize = std::env::var("VESPER_SUGAR_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4000);
    let mut rng = Rng(0x5eed_1157);
    let mut cases = vec![];
    for _ in 0..rounds {
        let (p, i) = CASES[rng.below(CASES.len())];
        let pattern = if rng.below(2) == 0 {
            mutate(&mut rng, p)
        } else {
            p.to_owned()
        };
        let invocation = if rng.below(2) == 0 {
            mutate(&mut rng, i)
        } else {
            i.to_owned()
        };
        let tail = (rng.below(3) == 0).then(|| " rest(); x".to_owned());
        let work = work_budgets()[rng.below(4)];
        cases.push(Case {
            pattern,
            invocation,
            tail,
            work,
        });
    }
    check_all(&cases);
}

#[test]
#[ignore = "speed measurement; run with --ignored --nocapture in release"]
fn matcher_speed() {
    let mut cases = corpus_cases();
    for &(p, i) in CASES {
        cases.push(Case {
            pattern: p.into(),
            invocation: i.into(),
            tail: Some(" next(); value".into()),
            work: 1 << 20,
        });
    }
    // One host call over all cases (`match_rule_batch`), so the time is
    // the matcher's and not the call boundary's.
    let mut text = String::new();
    let number = |text: &mut String, n: usize| {
        for k in 0..4 {
            text.push(char::from((n >> (7 * k)) as u8 & 127));
        }
    };
    for c in &cases {
        number(&mut text, c.pattern.len());
        number(&mut text, c.invocation.len());
        number(&mut text, c.tail.as_ref().map_or(0, |t| t.len() + 1));
        text.push_str(&c.pattern);
        text.push_str(&c.invocation);
    }
    let batch = || -> Vec<u64> {
        let call = vesper_port_abi::HostCall::new()
            .str(&text)
            .word(cases.len() as u64)
            .word(1 << 20);
        // SAFETY: as `vesper_match`.
        unsafe { call.seq(JIT_RUNTIME, |w| sugar().batch.call(w).unwrap()) }
    };
    let rust_words = || {
        let mut out: Vec<u64> = vec![];
        for c in &cases {
            out.extend(sugar_expand::match_rule_words(
                &c.pattern,
                &c.invocation,
                c.tail.as_deref(),
                c.work,
            ));
        }
        out
    };
    assert_eq!(batch(), rust_words(), "batch words");
    let time = |f: &dyn Fn()| {
        let mut best = std::time::Duration::MAX;
        for _ in 0..7 {
            let t = std::time::Instant::now();
            for _ in 0..20 {
                f();
            }
            best = best.min(t.elapsed());
        }
        best
    };
    let rust = time(&|| {
        std::hint::black_box(rust_words());
    });
    let vesper = time(&|| {
        std::hint::black_box(batch());
    });
    println!(
        "{} cases: rust {rust:?} vesper {vesper:?} ratio {:.2}x",
        cases.len(),
        vesper.as_secs_f64() / rust.as_secs_f64()
    );
}

struct Render {
    pattern: String,
    invocation: String,
    tail: Option<String>,
    template: String,
    max: usize,
}

const MARK: &str = "__sugar7_3_";

/// Which template stage a differential compares.
#[derive(Clone, Copy)]
enum Stage {
    Skeleton,
    Render,
    Pattern,
}

fn vesper_template(stage: Stage, r: &Render) -> Vec<u64> {
    let mut text = String::new();
    let number = |text: &mut String, n: usize| {
        for k in 0..4 {
            text.push(char::from((n >> (7 * k)) as u8 & 127));
        }
    };
    number(&mut text, r.pattern.len());
    number(&mut text, r.invocation.len());
    number(&mut text, r.tail.as_ref().map_or(0, |t| t.len() + 1));
    number(&mut text, r.template.len());
    number(&mut text, MARK.len());
    for part in [
        r.pattern.as_str(),
        &r.invocation,
        r.tail.as_deref().unwrap_or(""),
        &r.template,
        MARK,
    ] {
        text.push_str(part);
    }
    let call = vesper_port_abi::HostCall::new()
        .str(&text)
        .word(r.max as u64)
        .word(1 << 20);
    // SAFETY: as `vesper_match`.
    let f = match stage {
        Stage::Skeleton => &sugar().skeleton,
        Stage::Render => &sugar().render,
        Stage::Pattern => &sugar().pattern,
    };
    unsafe { call.seq(JIT_RUNTIME, |w| f.call(w).unwrap()) }
}

/// The cases that match, and the outcomes (skeleton or refusal) seen.
fn check_renders(stage: Stage, renders: &[Render]) -> (usize, usize) {
    let mut failures = vec![];
    let (mut matched, mut ok) = (0, 0);
    for r in renders {
        let rust_words = match stage {
            Stage::Skeleton => sugar_expand::template_skeleton_words,
            Stage::Render => sugar_expand::template_render_words,
            Stage::Pattern => sugar_expand::template_pattern_words,
        };
        let rust = rust_words(
            &r.pattern,
            &r.invocation,
            r.tail.as_deref(),
            &r.template,
            MARK,
            r.max,
            1 << 20,
        );
        let vesper = vesper_template(stage, r);
        matched += usize::from(rust[0] != 0);
        ok += usize::from(rust[0] == 1);
        if rust != vesper {
            failures.push(format!(
                "pattern {:?} invocation {:?} tail {:?} template {:?} max {}:\n  rust   {:?}\n  vesper {:?}",
                r.pattern, r.invocation, r.tail, r.template, r.max, rust, vesper
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} renders differ:\n{}",
        failures.len(),
        renders.len(),
        failures[..failures.len().min(20)].join("\n")
    );
    (matched, ok)
}

/// Rules (pattern and template) of the sugar sources, each against the
/// uses of its own source and a spread of the others.
fn corpus_renders() -> Vec<Render> {
    let mut rules = vec![];
    let mut uses = vec![];
    for (id, source) in SUGAR_FILES
        .iter()
        .filter_map(|file| std::fs::read_to_string(root().join(file)).ok())
        .flat_map(|text| rust_string_literals(&text))
        .filter(|s| s.contains("rule"))
        .enumerate()
    {
        let Ok(parse) = parser::parse_surface_cst(&source, Default::default(), true) else {
            continue;
        };
        let inner = |n: &parser::SyntaxNode| {
            let r = n.text_range();
            let (s, e) = (usize::from(r.start()), usize::from(r.end()));
            (e >= s + 2).then(|| source[s + 1..e - 1].to_owned())
        };
        for node in parse.syntax().descendants() {
            if node.kind() == parser::SUGAR_RULE {
                let part = |k| node.children().find(|n| n.kind() == k);
                if let (Some(Some(p)), Some(Some(t))) = (
                    part(parser::SUGAR_PATTERN).map(|n| inner(&n)),
                    part(parser::SUGAR_TEMPLATE).map(|n| inner(&n)),
                ) {
                    rules.push((id, p, t));
                }
            } else if matches!(
                node.kind(),
                parser::SUGAR_ITEM
                    | parser::SUGAR_PAT
                    | parser::SUGAR_STMT
                    | parser::SUGAR_EXPR
                    | parser::DOTTED_EXPR
                    | parser::PIPE_EXPR
                    | parser::TAGGED_LITERAL
            ) {
                let r = node.text_range();
                let s = significant_start(&node);
                let e = usize::from(r.end());
                uses.push((id, source[s..e].to_owned(), source[e..].to_owned()));
            }
        }
    }
    let mut renders = vec![];
    for (n, (id, p, t)) in rules.iter().enumerate() {
        let own = uses.iter().filter(|u| u.0 == *id);
        let spread = (0..8).map(|k| &uses[(n * 7 + k * 13) % uses.len().max(1)]);
        for (_, u, rest) in own.chain(spread.filter(|_| !uses.is_empty())) {
            renders.push(Render {
                pattern: p.clone(),
                invocation: u.clone(),
                tail: p.contains("$..").then(|| rest.clone()),
                template: t.clone(),
                max: 1 << 20,
            });
        }
    }
    renders
}

/// Templates over the rule examples: repetitions (nested, separated,
/// empty), splices, shared holes, grouping operands and refusals.
const TEMPLATES: &[(&str, &str, &str)] = &[
    (
        "rows { $( [ $( $v:expr ),* ] );* }",
        "rows { []; [f(1,2), 3] }",
        "rows($(row($($v),*)),*)",
    ),
    (
        "rows { $( [ $( $v:expr ),* ] );* }",
        "rows { []; [f(1,2), 3] }",
        "$(row($y,$($v),*)),*",
    ),
    (
        "rows { $( [ $( $v:expr ),* ] );* }",
        "rows { [1]; [2, 3] }",
        "$( $( $v + $v )+* );*",
    ),
    (
        "rows { $( [ $( $v:expr ),+ ] );+ }",
        "rows { [1]; [2, 3]; [4] }",
        "$( $( $v )|+ )=>*",
    ),
    ("rows { $( [ $( $v:expr ),* ] );* }", "rows { [1] }", "$v"),
    (
        "rows { $( [ $( $v:expr ),* ] );* }",
        "rows { [1] }",
        "$($v)*",
    ),
    (
        "rows { $( [ $( $v:expr ),* ] );* }",
        "rows { [] }",
        "$($($v)+)*",
    ),
    ("twice $e:expr", "twice f(a, b) + 1", "{ let t=$e; t + $e }"),
    ("twice $e:expr", "twice ((x))", "inner($e, ($e))"),
    ("twice $e:expr", "twice (x, y)", "$e"),
    ("twice $e:expr", "twice ((a), (b))", "$e"),
    ("twice $e:expr", "twice (((a)))", "$e"),
    ("twice $e:expr", "twice ()", "$e"),
    ("twice $e:expr", "twice 1", "$..e"),
    ("twice $e:expr", "twice 1", "$ e $  e"),
    ("twice $e:expr", "twice 1", "$"),
    ("twice $e:expr", "twice 1", "$ 3"),
    ("twice $e:expr", "twice 1", "$( $e"),
    ("twice $e:expr", "twice 1", "$( $e )"),
    ("twice $e:expr", "twice 1", "$( $e ) ab *"),
    ("twice $e:expr", "twice 1", "$( $e ) , ?"),
    ("twice $e:expr", "twice 1", "$( 1 )*"),
    ("twice $e:expr", "twice 1", "$x"),
    ("twice $e:expr", "twice 1", "`"),
    ("twice $e:expr", "twice 1", "/* open"),
    ("twice $e:expr", "twice 1", "$( $( $( $e )* )* )*"),
    (
        "call $f:ident ( $..a:args )",
        "call f(1, in x, inout y)",
        "$f($..a)",
    ),
    ("call $f:ident ( $..a:args )", "call f()", "$f($..a, 2)"),
    ("call $f:ident ( $..a:args )", "call f(1)", "$f($a)"),
    ("call $f:ident ( $..a:args )", "call f(1)", "$..f($..a)"),
    ("scoped $s:scope", "scoped { x(); y }", "{ $..s }"),
    ("scoped $s:scope", "scoped { x(); y }", "$s"),
    (
        "defer $b:block $..rest:scope",
        "defer { tidy(); };",
        "{ $..rest; $b }",
    ),
    (
        "defer $b:block $..rest:scope",
        "defer { tidy(); };",
        "{ $rest; $b }",
    ),
    ("each $..body:stmts", "each a(); b();", "$..body $..body"),
    (
        "items { $..i:items }",
        "items { fn a() {} struct B {} }",
        "mod m { $..i }",
    ),
    ("place $p:place", "place ((obj.field))", "read(in $p)"),
    (
        "swap inout $a:place with inout $b:place ;",
        "swap inout a[i] with inout s.y;",
        "{ let t = $a; $a = $b; $b = t; }",
    ),
    (
        "let2 $( $p:pat ),* = $e:expr",
        "let2 a, Some(b), _ = x",
        "match $e { $( $p => 1 ),* }",
    ),
    (
        "let2 $( $p:pat ),* = $e:expr",
        "let2 a = x",
        "$( $p ),+ $( $p )|*",
    ),
    ("$( $x:expr )* z", "a a a z", "[$($x),*]"),
    ("$( $x:expr )* z", "z", "[$($x),+]"),
    ("$( $x:expr )* z", "z", "[$($x),*]"),
    (
        "$( $( $x:expr ),* );*",
        "1, 2; ; 3",
        "$( [ $( $x ),* ] )..*",
    ),
    (
        "cast $e:expr as $t:ty",
        "cast x as Vec[u8]",
        "($e : $t) with state linear eff",
    ),
    ("pats ( $..ps:pats )", "pats (a, b, _)", "fn f($..ps) {}"),
    ("pats ( $..ps:pats )", "pats ()", "f($..ps, 1)"),
];

fn max_bytes() -> [usize; 4] {
    [1 << 20, 4096, 24, 7]
}

fn example_renders() -> Vec<Render> {
    let mut renders = vec![];
    for &(pattern, invocation, template) in TEMPLATES {
        for max in max_bytes() {
            for tail in [None, Some(" next(); value")] {
                renders.push(Render {
                    pattern: pattern.into(),
                    invocation: invocation.into(),
                    tail: tail.filter(|_| pattern.contains("$..")).map(str::to_owned),
                    template: template.into(),
                    max,
                });
            }
        }
    }
    renders
}

#[test]
fn skeleton_matches_on_the_template_examples() {
    let renders = example_renders();
    let (matched, ok) = check_renders(Stage::Skeleton, &renders);
    assert!(
        matched * 2 > renders.len() && ok > 40,
        "{matched} matched, {ok} ok"
    );
}

#[test]
fn render_matches_on_the_template_examples() {
    let renders = example_renders();
    let (matched, ok) = check_renders(Stage::Render, &renders);
    assert!(
        matched * 2 > renders.len() && ok > 30,
        "{matched} matched, {ok} ok"
    );
}

#[test]
fn skeleton_matches_on_the_sugar_test_suites() {
    let renders = corpus_renders();
    let (matched, ok) = check_renders(Stage::Skeleton, &renders);
    assert!(
        ok > 50,
        "{} renders, {matched} matched, {ok} ok",
        renders.len()
    );
}

#[test]
fn render_matches_on_the_sugar_test_suites() {
    let renders = corpus_renders();
    let (matched, ok) = check_renders(Stage::Render, &renders);
    assert!(
        ok > 40,
        "{} renders, {matched} matched, {ok} ok",
        renders.len()
    );
}

const TEMPLATE_FRAGMENTS: &[&str] = &[
    "$x", "$e", "$v", "$p", "$..a", "$..s", "$..e", "$(", ")*", ")+", "),*", ");+", ")|+", "$",
    "(", ")", "{", "}", ";", ",", "let", "t", "=", "in", "inout", "..", "`", "\"s\"", "1",
];

fn fuzzed_renders(seed: u64) -> Vec<Render> {
    let rounds: usize = std::env::var("VESPER_SUGAR_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4000);
    let mut rng = Rng(seed);
    let mut renders = vec![];
    for _ in 0..rounds {
        let (p, i, t) = TEMPLATES[rng.below(TEMPLATES.len())];
        let mut template: Vec<String> = t.split(' ').map(str::to_owned).collect();
        for _ in 0..=rng.below(3) {
            let at = rng.below(template.len() + 1);
            let f = TEMPLATE_FRAGMENTS[rng.below(TEMPLATE_FRAGMENTS.len())].to_owned();
            match rng.below(3) {
                0 if !template.is_empty() => {
                    template.remove(at.min(template.len() - 1));
                }
                1 if !template.is_empty() => {
                    let k = at.min(template.len() - 1);
                    template[k] = f;
                }
                _ => template.insert(at, f),
            }
        }
        let invocation = if rng.below(3) == 0 {
            mutate(&mut rng, i)
        } else {
            i.to_owned()
        };
        renders.push(Render {
            pattern: p.into(),
            invocation,
            tail: p.contains("$..").then(|| " rest(); x".to_owned()),
            template: template.join(if rng.below(4) == 0 { "" } else { " " }),
            max: max_bytes()[rng.below(4)],
        });
    }
    renders
}

#[test]
fn skeleton_matches_on_the_fuzzed_corpus() {
    check_renders(Stage::Skeleton, &fuzzed_renders(0x5eed_4b01));
}

#[test]
fn render_matches_on_the_fuzzed_corpus() {
    check_renders(Stage::Render, &fuzzed_renders(0x5eed_4b04));
}

// ---------------------------------------------------------- scope capture

/// Scope rules: the supported protocol and its refusals (unbound, resumed
/// twice, resumed before cleanup, two scopes).
const SCOPE_RULES: &[(&str, &str)] = &[
    (
        "defer $cleanup:block $..rest:scope",
        "{\n let exit = $..rest;\n $cleanup;\n exit.resume()\n }",
    ),
    ("holding $body:scope", "{let result=$body;result.resume()}"),
    (
        "defer $cleanup:block $..rest:scope",
        "{ $cleanup; $..rest }",
    ),
    (
        "defer $cleanup:block $..rest:scope",
        "{ let exit = $..rest; exit.resume(); exit.resume() }",
    ),
    (
        "defer $cleanup:block $..rest:scope",
        "{ let exit = $..rest; exit.resume(); $cleanup }",
    ),
    (
        "defer $cleanup:block $..rest:scope",
        "{ let exit = $..rest; let again = $..rest; $cleanup; exit.resume() }",
    ),
    (
        "defer $cleanup:block $..rest:scope",
        "{ let exit = $..rest; $cleanup; { exit.resume() } }",
    ),
];

/// Callers of the scope rules: exits of every kind, loops, closures,
/// handlers, regions, Fail rows and Option `?`.
const SCOPE_PROGRAMS: &[&str] = &[
    "fn early(inout n:i64, flag: bool)->i64 {\n defer { n = wrapping_add(n,1); }\n if flag { return 3; } 4\n}",
    "fn failed(inout n:i64)->i64 eff [Fail[RuntimeError]] {\n defer { n = wrapping_add(n,1); }\n Fail::raise(RuntimeError::DivisionByZero)\n}",
    "fn main()->i64 {\n let mut n:i64=0;\n let v = loop {\n defer { n = wrapping_add(n,1); }\n if n < 4 {continue;} break 5;\n };\n v\n}",
    "fn main()->i64 {\n let mut n:i64=0;\n loop {\n defer { n = wrapping_add(n,1); }\n if n < 4 {continue;} break;\n }\n n\n}",
    "fn f()->i64 { holding { 41 } }",
    "fn f()->i64 { holding { if g() { return 1; } 2 } }",
    "fn f(xs: Vec[i64])->i64 {\n defer { log(); }\n for x in xs { if x > 3 { return x; } }\n 0\n}",
    "fn f()->i64 {\n defer { log(); }\n loop { if g() { return 7; } break; }\n 0\n}",
    "fn f()->Option[i64] {\n defer { log(); }\n let x = g()?;\n Option::Some(x)\n}",
    "fn f()->Option[i64] eff [Fail[RuntimeError]] {\n defer {}\n let x = Some(1)?;\n Some(x)\n}",
    "fn f()->Option[(i64, bool)] {\n defer { log(); }\n let x = g()?.h()?;\n Option::Some((x, true))\n}",
    "fn f()->i64 eff [Fail[RuntimeError], Fail[ParseError]] {\n defer { log(); }\n if g() { return 1; }\n parse()\n}",
    "fn f()->i64 eff [Fail[RuntimeError], Fail[RuntimeError]] {\n defer { log(); }\n 3\n}",
    "effect Stop {fn stop()->Never;}\nfn f()->i64 eff [Stop]{\n defer {}\n Stop::stop()\n}",
    "linear effect Ask { fn ask() -> i64; }\nfn f()->i64 eff [Ask] {\n defer { log(); }\n Ask::ask()\n}",
    "fn f()->i64 eff [ConstTime, DetFloat] {\n defer { log(); }\n 3\n}",
    "fn f()->i64 {\n handle stop:Fail[i64] in {\n defer {}\n stop.raise(3)\n } with {return v=>v,raise(e,_)=>e,}\n}",
    "fn f()->i64 {\n handle Fail[i64] in {\n defer { log(); }\n if g() { return 2; }\n 1\n } with {return v=>v,raise(e,_)=>e,}\n}",
    "fn f()->i64 {\n defer { log(); }\n let k = |x: i64| -> i64 { return x; };\n k(2)\n}",
    "fn f()->i64 {\n let k = || -> i64 eff [Fail[RuntimeError]] {\n defer { log(); }\n if g() { return 1; }\n 2\n };\n 3\n}",
    "fn f()->i64 {\n let k = || {\n defer { log(); }\n 2\n };\n 3\n}",
    "fn f()->i64 {\n defer { log(); }\n handle Fail[i64] in { if g() { return 1; } 2 } with {return v=>v,raise(e,_)=>e,}\n}",
    "fn f()->i64 {\n defer { log(); }\n handle Fail[i64] in { 2 } with {return v=>{ return v; },raise(e,_)=>e,}\n}",
    "fn f()->i64 {\n defer { log(); }\n region r {\n if g() { return 1; }\n }\n 2\n}",
    "fn f()->i64 {\n loop {\n defer { log(); }\n if a() { break; }\n if b() { continue; }\n if c() { return 4; }\n }\n 0\n}",
    "fn f()->i64 {\n let v = loop {\n defer { log(); }\n if a() { break 1; }\n if c() { return 4; }\n break 2;\n };\n v\n}",
    "fn f()->i64 {\n for i in 0..3 {\n defer { log(); }\n if i == 1 { continue; }\n loop { if b() { return 3; } break; }\n }\n 0\n}",
    "fn f()->fn() -> i64 {\n defer { log(); }\n for i in 0..3 { return g; }\n g\n}",
    "fn f()->dyn Show {\n defer { log(); }\n loop { return g(); }\n}",
    "impl Thing {\n fn m(self)->i64 {\n defer { log(); }\n if g() { return 1; }\n 2\n }\n}",
    "fn f[e]()->i64 eff [e] {\n defer { log(); }\n 2\n}",
    "fn f()->i64 {\n defer { log(); }\n let x = 1;\n defer { other(); }\n x\n}",
    "fn f()->i64 {\n defer { log(); }\n match g() { 1 => return 2, _ => 3 }\n}",
    "fn f()->Option[i64] {\n defer { log(); }\n let k = || -> Option[i64] { let y = g()?; Option::Some(y) };\n k()\n}",
    "fn f()->Option[i64] {\n defer { log(); }\n handle Fail[i64] in { let y = g()?; Option::Some(y) } with {return v=>v,raise(e,_)=>Option::None,}\n}",
    "fn f()->i64 {\n defer { log(); }\n return;\n}",
    "fn f()->i64 {\n defer { log() }\n while_true { 3 }\n}",
];

struct ScopeCase {
    render: Render,
    source: String,
    call: std::ops::Range<usize>,
}

fn vesper_scope(c: &ScopeCase) -> Vec<u64> {
    let r = &c.render;
    let mut text = String::new();
    let number = |text: &mut String, n: usize| {
        for k in 0..4 {
            text.push(char::from((n >> (7 * k)) as u8 & 127));
        }
    };
    number(&mut text, r.pattern.len());
    number(&mut text, r.invocation.len());
    number(&mut text, r.tail.as_ref().map_or(0, |t| t.len() + 1));
    number(&mut text, r.template.len());
    number(&mut text, MARK.len());
    number(&mut text, c.source.len());
    number(&mut text, c.call.start);
    number(&mut text, c.call.end);
    for part in [
        r.pattern.as_str(),
        &r.invocation,
        r.tail.as_deref().unwrap_or(""),
        &r.template,
        MARK,
        &c.source,
    ] {
        text.push_str(part);
    }
    let call = vesper_port_abi::HostCall::new()
        .str(&text)
        .word(r.max as u64)
        .word(1 << 20);
    // SAFETY: as `vesper_match`.
    unsafe { call.seq(JIT_RUNTIME, |w| sugar().scope.call(w).unwrap()) }
}

/// The source `program` under each scope rule's declaration, with a case
/// per statement or expression sugar use and rule.
fn scope_cases(program: &str, cases: &mut Vec<ScopeCase>) {
    for (k, (pattern, template)) in SCOPE_RULES.iter().enumerate() {
        let sort = if pattern.starts_with("holding") {
            "expr"
        } else {
            "stmt"
        };
        let name = pattern.split(' ').next().unwrap();
        let source =
            format!("sugar {name}:{sort} {{ rule ({pattern}) => {{{template}}} }}\n{program}");
        let Ok(parse) = parser::parse_surface_cst(&source, Default::default(), true) else {
            continue;
        };
        for node in parse.syntax().descendants() {
            if !matches!(node.kind(), parser::SUGAR_STMT | parser::SUGAR_EXPR) {
                continue;
            }
            let s = significant_start(&node);
            let e = usize::from(node.text_range().end());
            // `block_end`: the enclosing block's closing brace.
            let mut depth = 0usize;
            let mut end = None;
            for (i, b) in source.bytes().enumerate().skip(e) {
                if b == b'{' {
                    depth += 1;
                } else if b == b'}' {
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                    depth -= 1;
                }
            }
            let tail = pattern
                .contains("$..")
                .then(|| end.map(|end| source[e..end].to_owned()))
                .flatten();
            if pattern.contains("$..") && tail.is_none() {
                continue;
            }
            cases.push(ScopeCase {
                render: Render {
                    pattern: (*pattern).into(),
                    invocation: source[s..e].to_owned(),
                    tail,
                    template: (*template).into(),
                    max: match (k + cases.len()) % 4 {
                        0 => 200,
                        1 => 420,
                        _ => 1 << 20,
                    },
                },
                source: source.clone(),
                call: s..e,
            });
        }
    }
}

/// The cases that match, and those that lower.
fn check_scopes(cases: &[ScopeCase]) -> (usize, usize) {
    let mut failures = vec![];
    let (mut matched, mut ok) = (0, 0);
    let mut outcomes = std::collections::BTreeMap::<String, usize>::new();
    for c in cases {
        let r = &c.render;
        let rust = sugar_expand::template_scope_words(
            &r.pattern,
            &r.invocation,
            r.tail.as_deref(),
            &r.template,
            MARK,
            &c.source,
            c.call.clone(),
            r.max,
            1 << 20,
        );
        let vesper = vesper_scope(c);
        let outcome = match rust[0] {
            0 => "no match".to_owned(),
            1 if rust[1] != 0 => "lowered with a return effect".to_owned(),
            1 => "lowered".to_owned(),
            _ => rust[2..].iter().map(|&b| char::from(b as u8)).collect(),
        };
        *outcomes.entry(outcome).or_default() += 1;
        matched += usize::from(rust[0] != 0);
        ok += usize::from(rust[0] == 1);
        if rust != vesper {
            let text = |w: &[u64]| -> String {
                w.iter()
                    .map(|&b| if b < 128 { char::from(b as u8) } else { '?' })
                    .collect()
            };
            failures.push(format!(
                "source {:?} call {:?} template {:?} max {}:\n  rust   {:?}\n  vesper {:?}",
                c.source,
                c.call,
                r.template,
                r.max,
                text(&rust),
                text(&vesper)
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} scope cases differ:\n{}",
        failures.len(),
        cases.len(),
        failures[..failures.len().min(12)].join("\n")
    );
    println!("{outcomes:#?}");
    (matched, ok)
}

#[test]
fn scope_matches_on_the_scope_examples() {
    let mut cases = vec![];
    for program in SCOPE_PROGRAMS {
        scope_cases(program, &mut cases);
    }
    let (matched, ok) = check_scopes(&cases);
    assert!(
        matched > 60 && ok > 20,
        "{} cases, {matched} matched, {ok} ok",
        cases.len()
    );
}

/// Fragments the scope fuzzer splices into the callers.
const SCOPE_FRAGMENTS: &[&str] = &[
    "return 1;",
    "return;",
    "break;",
    "break 2;",
    "continue;",
    "g()?;",
    "x?",
    "loop {",
    "}",
    "{",
    "for i in xs {",
    "|| {",
    "|x: i64| -> i64 {",
    "handle Fail[i64] in {",
    "} with {return v=>v,raise(e,_)=>e,}",
    "region r {",
    "if a() {",
    "defer { log(); }",
    ";",
    "holding { 1 }",
    "eff [Fail[RuntimeError]]",
    "-> Option[i64]",
    "match x { _ => return 3 }",
];

#[test]
fn scope_matches_on_the_fuzzed_corpus() {
    let rounds: usize = std::env::var("VESPER_SUGAR_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4000)
        / 8;
    let mut rng = Rng(0x5eed_4b05);
    let mut cases = vec![];
    for _ in 0..rounds {
        let base = SCOPE_PROGRAMS[rng.below(SCOPE_PROGRAMS.len())];
        let mut parts: Vec<String> = base.split(' ').map(str::to_owned).collect();
        for _ in 0..=rng.below(3) {
            let at = rng.below(parts.len() + 1);
            let f = SCOPE_FRAGMENTS[rng.below(SCOPE_FRAGMENTS.len())].to_owned();
            match rng.below(3) {
                0 if !parts.is_empty() => {
                    parts.remove(at.min(parts.len() - 1));
                }
                1 if !parts.is_empty() => {
                    let k = at.min(parts.len() - 1);
                    parts[k] = f;
                }
                _ => parts.insert(at, f),
            }
        }
        scope_cases(&parts.join(" "), &mut cases);
    }
    check_scopes(&cases);
}

/// Pattern rules: literal binders, shorthand fields, binders spliced from
/// holes, repeated names and refusals.
const PATTERN_TEMPLATES: &[(&str, &str, &str)] = &[
    ("present $p:pat", "present value", "Option::Some($p)"),
    ("present $p:pat", "present (a, _)", "Option::Some($p)"),
    (
        "pair $a:pat $b:pat",
        "pair x y",
        "(x, $a, Point { x, y: $b })",
    ),
    ("pt $a:pat", "pt q", "Point { x, y: $a }"),
    ("pt $a:pat", "pt q", "Point { x: x, y }"),
    ("pt $a:pat", "pt q", "Point { x:\n  x, y: (y, y) }"),
    ("both $a:pat", "both z", "(w, w, Wrap { w }, $a)"),
    (
        "many $( $p:pat ),*",
        "many a, b, c",
        "($( Some($p) ),*, rest)",
    ),
    ("many $( $p:pat ),*", "many a, b", "[$( $p ),*]"),
    ("lit $e:expr", "lit 3", "Option::Some(x) | y"),
    ("lit $e:expr", "lit 3", "Num($e)"),
    ("ign {}", "ign {}", "shadow"),
    ("ign {}", "ign {}", "_"),
    ("ign {}", "ign {}", "(a, b) => b"),
    ("ign {}", "ign {}", "Ctor { a: Inner { b, c: d }, e }"),
];

fn pattern_renders() -> Vec<Render> {
    let mut renders = example_renders();
    for &(pattern, invocation, template) in PATTERN_TEMPLATES {
        for max in max_bytes() {
            renders.push(Render {
                pattern: pattern.into(),
                invocation: invocation.into(),
                tail: None,
                template: template.into(),
                max,
            });
        }
    }
    renders
}

#[test]
fn pattern_hygiene_matches_on_the_template_examples() {
    let (matched, ok) = check_renders(Stage::Pattern, &pattern_renders());
    assert!(matched > 100 && ok > 30, "{matched} matched, {ok} ok");
}

#[test]
fn pattern_hygiene_matches_on_the_sugar_test_suites() {
    check_renders(Stage::Pattern, &corpus_renders());
}

#[test]
fn pattern_hygiene_matches_on_the_fuzzed_corpus() {
    check_renders(Stage::Pattern, &fuzzed_renders(0x5eed_4b06));
}

// ---------------------------------------------------------------- driver

/// One expansion of the driver, as `sugar_expand_words` encodes it and as
/// Rust's `expand_sugar_for_execution` returns it. Effect rows compare by
/// their `Debug` text: Vesper returns the row's source, re-parsed here the
/// way `read_definition` does.
#[derive(Debug, PartialEq)]
enum Expansion {
    Diagnostic {
        code: String,
        message: String,
        span: (usize, usize),
        related: Vec<(usize, usize, String)>,
    },
    Unchanged,
    Expanded {
        source: String,
        fresh_prefix: String,
        regions: Vec<String>,
        mappings: Vec<(usize, usize, usize, usize, bool)>,
    },
}

fn emits_row(text: &str) -> String {
    let wrapped = format!("fn __sugar_row() {text} {{}}");
    match parser::rust_parse(&wrapped).module.items.into_iter().next() {
        Some(vesper_core::ast::Item::Function(f)) => format!("{:?}", f.effects),
        _ => String::new(),
    }
}

fn region_text(
    expanded: (usize, usize),
    holes: &[(usize, usize)],
    places: &[(usize, usize, u64)],
    emits: &str,
    call: (usize, usize),
    rule: (usize, usize),
    import: Option<usize>,
) -> String {
    format!(
        "{expanded:?} holes {holes:?} places {places:?} emits {emits} call {call:?} rule {rule:?} import {import:?}"
    )
}

/// A source with the caller's imports, as `expand_sugar_with_scopes_for_execution`
/// takes them: (alias, declaration) per import, the definition scopes
/// (`groups`, shared by `scope_of`; empty for none) and the visible imports.
#[derive(Clone, Debug, Default)]
struct Program {
    source: String,
    imports: Vec<(String, String)>,
    groups: Vec<Vec<(String, usize)>>,
    scope_of: Vec<usize>,
    visible: Vec<usize>,
}

impl Program {
    fn plain(source: &str) -> Self {
        Program {
            source: source.to_owned(),
            ..Default::default()
        }
    }
    fn is_plain(&self) -> bool {
        self.imports.is_empty() && self.scope_of.is_empty() && self.visible.is_empty()
    }
}

fn rust_expand(source: &str, include_tests: bool) -> Expansion {
    rust_expand_program(&Program::plain(source), include_tests)
}

fn rust_expand_program(p: &Program, include_tests: bool) -> Expansion {
    let imports: Vec<(&str, &str)> = p
        .imports
        .iter()
        .map(|(a, d)| (a.as_str(), d.as_str()))
        .collect();
    let scopes: Vec<&[(String, usize)]> =
        p.scope_of.iter().map(|&g| p.groups[g].as_slice()).collect();
    let result = if p.is_plain() {
        sugar_expand::expand_sugar_for_execution(&p.source, include_tests)
    } else {
        sugar_expand::expand_sugar_with_scopes_for_execution(
            &p.source,
            &imports,
            &scopes,
            &p.visible,
            include_tests,
        )
    };
    match result {
        Err(d) => Expansion::Diagnostic {
            code: d.code,
            message: d.message,
            span: (d.span.start, d.span.end),
            related: d
                .related
                .into_iter()
                .map(|l| (l.span.start, l.span.end, l.message))
                .collect(),
        },
        Ok(None) => Expansion::Unchanged,
        Ok(Some(x)) => Expansion::Expanded {
            source: x.source,
            fresh_prefix: x.fresh_prefix,
            regions: x
                .regions
                .iter()
                .zip(&x.import_origins)
                .map(|(r, &import)| {
                    let places: Vec<_> = r
                        .places
                        .iter()
                        .map(|(s, p)| {
                            let pass = match p {
                                vesper_core::ast::SugarPass::In => 1,
                                vesper_core::ast::SugarPass::Inout => 2,
                                vesper_core::ast::SugarPass::Out => 3,
                                vesper_core::ast::SugarPass::Sink => 4,
                            };
                            (s.start, s.end, pass)
                        })
                        .collect();
                    let holes: Vec<_> = r.holes.iter().map(|h| (h.start, h.end)).collect();
                    region_text(
                        (r.expanded.start, r.expanded.end),
                        &holes,
                        &places,
                        &format!("{:?}", r.emits),
                        (r.call.start, r.call.end),
                        (r.rule.start, r.rule.end),
                        import,
                    )
                })
                .collect(),
            mappings: x
                .mappings
                .iter()
                .map(|m| {
                    (
                        m.expanded.start,
                        m.expanded.end,
                        m.original.start,
                        m.original.end,
                        m.copied,
                    )
                })
                .collect(),
        },
    }
}

struct Words<'a>(&'a [u64], usize);

impl Words<'_> {
    fn next(&mut self) -> u64 {
        let w = self.0.get(self.1).copied().unwrap_or(u64::MAX);
        self.1 += 1;
        w
    }
    fn n(&mut self) -> usize {
        self.next() as usize
    }
    fn text(&mut self) -> String {
        let len = self.n().min(self.0.len());
        let bytes: Vec<u8> = (0..len).map(|_| self.next() as u8).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

fn vesper_expand(source: &str, include_tests: bool) -> Expansion {
    vesper_expand_program(&Program::plain(source), include_tests)
}

/// `sugar_expand_scoped_words`' input text (see lib.ves).
fn scoped_text(p: &Program) -> String {
    let mut text = String::new();
    let number = |text: &mut String, n: usize| {
        for k in 0..4 {
            text.push(char::from((n >> (7 * k)) as u8 & 127));
        }
    };
    let names: Vec<&(String, usize)> = p.groups.iter().flatten().collect();
    number(&mut text, p.source.len());
    number(&mut text, p.imports.len());
    number(&mut text, p.scope_of.len());
    number(&mut text, p.groups.len());
    number(&mut text, names.len());
    number(&mut text, p.visible.len());
    for (alias, decl) in &p.imports {
        number(&mut text, alias.len());
        number(&mut text, decl.len());
    }
    for g in &p.scope_of {
        number(&mut text, *g);
    }
    for g in &p.groups {
        number(&mut text, g.len());
    }
    for (name, id) in &names {
        number(&mut text, name.len());
        number(&mut text, *id);
    }
    for v in &p.visible {
        number(&mut text, *v);
    }
    text.push_str(&p.source);
    for (alias, decl) in &p.imports {
        text.push_str(alias);
        text.push_str(decl);
    }
    for (name, _) in &names {
        text.push_str(name);
    }
    text
}

fn vesper_expand_program(p: &Program, include_tests: bool) -> Expansion {
    let words = if p.is_plain() {
        let call = vesper_port_abi::HostCall::new()
            .str(&p.source)
            .word(u64::from(include_tests))
            .word(0);
        // SAFETY: as `vesper_match`.
        unsafe { call.seq(JIT_RUNTIME, |w| sugar().expand.call(w).unwrap()) }
    } else {
        let text = scoped_text(p);
        let call = vesper_port_abi::HostCall::new()
            .str(&text)
            .word(u64::from(include_tests))
            .word(0);
        // SAFETY: as `vesper_match`.
        unsafe { call.seq(JIT_RUNTIME, |w| sugar().expand_scoped.call(w).unwrap()) }
    };
    let mut w = Words(&words, 0);
    match w.next() {
        2 => {
            let code = w.text();
            let message = w.text();
            let span = (w.n(), w.n());
            let related = (0..w.n().min(words.len()))
                .map(|_| (w.n(), w.n(), w.text()))
                .collect();
            Expansion::Diagnostic {
                code,
                message,
                span,
                related,
            }
        }
        0 => Expansion::Unchanged,
        _ => {
            let source = w.text();
            let fresh_prefix = w.text();
            let regions = (0..w.n().min(words.len()))
                .map(|_| {
                    let expanded = (w.n(), w.n());
                    let holes: Vec<_> = (0..w.n().min(words.len()))
                        .map(|_| (w.n(), w.n()))
                        .collect();
                    let places: Vec<_> = (0..w.n().min(words.len()))
                        .map(|_| (w.n(), w.n(), w.next()))
                        .collect();
                    let row = w.text();
                    let emits = emits_text(&row);
                    let call = (w.n(), w.n());
                    let rule = (w.n(), w.n());
                    let import = Some(w.next())
                        .filter(|&i| i != u64::MAX)
                        .map(|i| i as usize);
                    region_text(expanded, &holes, &places, &emits, call, rule, import)
                })
                .collect();
            let mappings = (0..w.n().min(words.len()))
                .map(|_| (w.n(), w.n(), w.n(), w.n(), w.next() != 0))
                .collect();
            Expansion::Expanded {
                source,
                fresh_prefix,
                regions,
                mappings,
            }
        }
    }
}

/// The `Debug` text of the effect row `row` (empty: no `emits` clause).
fn emits_text(row: &str) -> String {
    if row.is_empty() {
        return format!("{:?}", vesper_core::ast::Effects::default());
    }
    emits_row(row)
}

/// Compare the driver on each program with and without test items; return
/// (programs, expanded) and print the outcome histogram.
fn check_expansions(programs: &[String]) -> (usize, usize) {
    let programs: Vec<Program> = programs.iter().map(|s| Program::plain(s)).collect();
    check_programs(&programs)
}

/// `check_expansions` for programs with imports.
fn check_programs(programs: &[Program]) -> (usize, usize) {
    let mut failures = vec![];
    let mut outcomes = std::collections::BTreeMap::<String, usize>::new();
    let mut differ = std::collections::BTreeMap::<String, usize>::new();
    let mut expanded = 0;
    for program in programs {
        for include_tests in [true, false] {
            let rust = rust_expand_program(program, include_tests);
            let vesper = vesper_expand_program(program, include_tests);
            let key = match &rust {
                Expansion::Diagnostic { message, .. } => message.clone(),
                Expansion::Unchanged => "unchanged".into(),
                Expansion::Expanded { .. } => {
                    expanded += 1;
                    "expanded".into()
                }
            };
            *outcomes.entry(key).or_default() += 1;
            if rust != vesper {
                let short = |e: &Expansion| match e {
                    Expansion::Diagnostic { message, .. } => message.clone(),
                    Expansion::Unchanged => "unchanged".into(),
                    Expansion::Expanded { .. } => "expanded".into(),
                };
                *differ
                    .entry(format!("{} / {}", short(&rust), short(&vesper)))
                    .or_default() += 1;
                failures.push(format!(
                    "program {program:?} tests {include_tests}:\n  rust   {rust:?}\n  vesper {vesper:?}"
                ));
            }
        }
    }
    eprintln!("{} programs, outcomes {outcomes:?}", programs.len());
    eprintln!("differences (rust / vesper) {differ:#?}");
    println!(
        "flip-gate differential differences={} cases={}",
        failures.len(),
        programs.len() * 2
    );
    assert!(
        failures.is_empty(),
        "{} of {} expansions differ:\n{}",
        failures.len(),
        programs.len() * 2,
        failures
            .iter()
            .take(10)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    (programs.len(), expanded)
}

/// The scope programs under each scope rule, as `scope_cases` builds them.
fn scope_programs(program: &str, out: &mut Vec<String>) {
    for (pattern, template) in SCOPE_RULES {
        let sort = if pattern.starts_with("holding") {
            "expr"
        } else {
            "stmt"
        };
        let name = pattern.split(' ').next().unwrap();
        out.push(format!(
            "sugar {name}:{sort} {{ rule ({pattern}) => {{{template}}} }}\n{program}"
        ));
    }
}

fn suite_programs() -> Vec<String> {
    SUGAR_FILES
        .iter()
        .filter_map(|file| std::fs::read_to_string(root().join(file)).ok())
        .flat_map(|text| rust_string_literals(&text))
        .filter(|s| s.contains("sugar"))
        .collect()
}

#[test]
fn driver_matches_on_the_sugar_test_suites() {
    let (programs, expanded) = check_expansions(&suite_programs());
    assert!(
        programs > 50 && expanded > 50,
        "{programs} programs, {expanded} expanded"
    );
}

#[test]
fn driver_matches_on_the_scope_examples() {
    let mut programs = vec![];
    for program in SCOPE_PROGRAMS {
        scope_programs(program, &mut programs);
    }
    check_expansions(&programs);
}

#[test]
fn driver_matches_on_the_fuzzed_corpus() {
    let rounds: usize = std::env::var("VESPER_SUGAR_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4000)
        / 8;
    let suites = suite_programs();
    let mut rng = Rng(0x5eed_4c01);
    let mut programs = vec![];
    for _ in 0..rounds {
        let base = if rng.below(2) == 0 && !suites.is_empty() {
            suites[rng.below(suites.len())].clone()
        } else {
            let mut one = vec![];
            scope_programs(SCOPE_PROGRAMS[rng.below(SCOPE_PROGRAMS.len())], &mut one);
            one.swap_remove(rng.below(one.len()))
        };
        let mut parts: Vec<String> = base.split(' ').map(str::to_owned).collect();
        for _ in 0..=rng.below(3) {
            let at = rng.below(parts.len() + 1);
            let f = if rng.below(2) == 0 {
                SCOPE_FRAGMENTS[rng.below(SCOPE_FRAGMENTS.len())]
            } else {
                FRAGMENTS[rng.below(FRAGMENTS.len())]
            }
            .to_owned();
            match rng.below(3) {
                0 if !parts.is_empty() => {
                    parts.remove(at.min(parts.len() - 1));
                }
                1 if !parts.is_empty() => {
                    let k = at.min(parts.len() - 1);
                    parts[k] = f;
                }
                _ => parts.insert(at, f),
            }
        }
        programs.push(parts.join(" "));
    }
    check_expansions(&programs);
}

#[test]
#[ignore = "speed measurement; run with --ignored --nocapture in release"]
fn driver_speed() {
    let programs = suite_programs();
    let time = |f: &dyn Fn(&str)| {
        let start = std::time::Instant::now();
        for _ in 0..5 {
            for p in &programs {
                f(p);
            }
        }
        start.elapsed()
    };
    let _ = vesper_expand("", true);
    let rust = time(&|p| {
        std::hint::black_box(sugar_expand::expand_sugar_for_execution(p, true).ok());
    });
    let vesper = time(&|p| {
        std::hint::black_box(vesper_expand(p, true));
    });
    eprintln!(
        "{} programs x5: rust {rust:?}, vesper {vesper:?}, ratio {:.2}",
        programs.len(),
        vesper.as_secs_f64() / rust.as_secs_f64()
    );
}

#[test]
fn nested_tag_values_match_in_an_imported_alias() {
    let definition = r#"pub sugar json:tag {
        rule (json { [$($v:tag_value),*] }) => { array($($v),*) }
        rule (json { $($k:expr: $v:tag_value),* }) => { object($(pair($k,$v)),*) }
    }"#;
    let program = Program {
        source: r#"fn f() { let x = j { "items": [{ "city": get_city() }, {}] }; }"#.into(),
        imports: vec![("j".into(), definition.into())],
        visible: vec![0],
        ..Default::default()
    };
    let rust = rust_expand_program(&program, true);
    assert!(matches!(rust, Expansion::Expanded { .. }), "{rust:?}");
    assert_eq!(rust, vesper_expand_program(&program, true));
    let adjacent = Program {
        source: r#"fn f() { let x = json{ "city": "Oslo" }; }"#.into(),
        imports: vec![("json".into(), definition.into())],
        visible: vec![0],
        ..Default::default()
    };
    let rust = rust_expand_program(&adjacent, true);
    assert!(matches!(rust, Expansion::Diagnostic { .. }), "{rust:?}");
    assert_eq!(rust, vesper_expand_program(&adjacent, true));
}

/// Caller hygiene on a source with one expansion and many distinct names:
/// the name grouping stays near linear in the references.
#[test]
fn driver_matches_with_many_names() {
    let mut program =
        String::from("sugar twice:stmt { rule (twice $b:block) => {{ $b; $b; }} }\nfn f() {\n");
    for i in 0..20_000 {
        program.push_str(&format!(" let name{i} = {i};\n"));
    }
    program.push_str(" twice { name0; }\n}\n");
    let _ = vesper_expand("", true);
    let start = std::time::Instant::now();
    let rust = rust_expand(&program, true);
    let rust_time = start.elapsed();
    let start = std::time::Instant::now();
    let vesper = vesper_expand(&program, true);
    let vesper_time = start.elapsed();
    eprintln!("rust {rust_time:?}, vesper {vesper_time:?}");
    assert!(matches!(rust, Expansion::Expanded { .. }), "{rust:?}");
    assert_eq!(rust, vesper);
    assert!(vesper_time.as_secs() < 60, "{vesper_time:?}");
}

/// The imports' own examples (crates/vesper-syntax/tests/sugar_expand.rs)
/// and their refusals.
fn import_examples() -> Vec<Program> {
    let inner = "pub sugar inner:expr {rule (inner $x:expr $b:block) => { $x }}";
    let outer = "pub sugar outer:expr {rule(outer $x:expr $b:block)=>{hidden $x {}}}";
    let private = "sugar hidden:expr {rule(hidden $x:expr $b:block)=>{10 + $x}}";
    let hidden = vec![("hidden".to_owned(), 1)];
    let imports = |list: &[(&str, &str)]| {
        list.iter()
            .map(|(a, d)| (a.to_string(), d.to_string()))
            .collect::<Vec<_>>()
    };
    vec![
        Program {
            source: "sugar outer:expr {rule (outer $x:expr $b:block) => { renamed $x {} }} fn main()->i64{outer 12 {} }".into(),
            imports: imports(&[("renamed", inner)]),
            visible: vec![0],
            ..Default::default()
        },
        Program {
            source: "sugar hidden:expr {rule(hidden $x:expr $b:block)=>{33}} fn main(){outer 2 {} }".into(),
            imports: imports(&[("outer", outer), ("hidden", private)]),
            groups: vec![hidden.clone()],
            scope_of: vec![0, 0],
            visible: vec![0],
        },
        // The scope of the outer import differs from the private one's.
        Program {
            source: "fn main(){outer 2 {} + hidden 1 {} }".into(),
            imports: imports(&[("outer", outer), ("hidden", private)]),
            groups: vec![hidden.clone(), vec![]],
            scope_of: vec![0, 1],
            visible: vec![0, 1],
        },
        // Refusals: a missing scope, an invalid import, a duplicate alias,
        // an unknown scope binding, a broken declaration, no declaration.
        Program {
            source: "fn main(){outer 2 {} }".into(),
            imports: imports(&[("outer", outer), ("hidden", private)]),
            groups: vec![hidden.clone()],
            scope_of: vec![0],
            visible: vec![0],
        },
        Program {
            source: "fn main(){outer 2 {} }".into(),
            imports: imports(&[("outer", outer)]),
            visible: vec![3],
            ..Default::default()
        },
        Program {
            source: "fn main(){same 2 {} }".into(),
            imports: imports(&[("same", inner), ("same", private)]),
            visible: vec![0, 1],
            ..Default::default()
        },
        Program {
            source: "fn main(){outer 2 {} }".into(),
            imports: imports(&[("outer", outer)]),
            groups: vec![vec![("hidden".to_owned(), 7)]],
            scope_of: vec![0],
            visible: vec![0],
        },
        Program {
            source: "fn main(){outer 2 {} }".into(),
            imports: imports(&[("outer", "pub sugar outer:expr {rule(outer")]),
            visible: vec![0],
            ..Default::default()
        },
        Program {
            source: "fn main(){outer 2 {} }".into(),
            imports: imports(&[("outer", "fn outer() {}")]),
            visible: vec![0],
            ..Default::default()
        },
    ]
}

/// The sugar declarations of `source`: (start, end, name).
fn declarations(source: &str) -> Vec<(usize, usize, String)> {
    let Ok(parse) = parser::parse_surface_cst(source, Default::default(), true) else {
        return vec![];
    };
    parse
        .syntax()
        .descendants()
        .filter(|n| n.kind() == parser::SUGAR_DECL)
        .filter(|n| {
            !n.ancestors()
                .skip(1)
                .any(|a| a.kind() == parser::SUGAR_DECL)
        })
        .filter_map(|n| {
            let r = n.text_range();
            let (s, e) = (usize::from(r.start()), usize::from(r.end()));
            let text = &source[s..e];
            let at = text.find("sugar")? + "sugar".len();
            let name: String = text[at..]
                .trim_start()
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            (!name.is_empty()).then_some((s, e, name))
        })
        .collect()
}

/// Programs whose declarations move into imports: all of them visible
/// under their names; under aliases (the uses renamed); behind one shared
/// definition scope with only the first visible and the last kept local.
fn imported_programs(sources: &[String]) -> Vec<Program> {
    let mut out = vec![];
    for source in sources {
        let decls = declarations(source);
        if decls.is_empty() {
            continue;
        }
        let mut rest = source.clone();
        for (s, e, _) in decls.iter().rev() {
            rest.replace_range(*s..*e, &" ".repeat(e - s));
        }
        let imports: Vec<(String, String)> = decls
            .iter()
            .map(|(s, e, name)| (name.clone(), source[*s..*e].to_owned()))
            .collect();
        let all: Vec<usize> = (0..imports.len()).collect();
        out.push(Program {
            source: rest.clone(),
            imports: imports.clone(),
            visible: all.clone(),
            ..Default::default()
        });
        let mut renamed = rest.clone();
        let mut aliased = imports.clone();
        for (alias, _) in aliased.iter_mut() {
            let new = format!("{alias}_alias");
            renamed = renamed.replace(alias.as_str(), &new);
            *alias = new;
        }
        out.push(Program {
            source: renamed,
            imports: aliased,
            visible: all.clone(),
            ..Default::default()
        });
        let group: Vec<(String, usize)> = decls
            .iter()
            .enumerate()
            .map(|(i, (_, _, name))| (name.clone(), i))
            .collect();
        let (ls, le, _) = decls.last().unwrap();
        let mut mixed = rest.clone();
        mixed.replace_range(*ls..*le, &source[*ls..*le]);
        out.push(Program {
            source: mixed,
            imports: imports.clone(),
            groups: vec![group],
            scope_of: vec![0; imports.len()],
            visible: vec![0],
        });
    }
    out
}

fn catalog_check(module: &str, program: &str) -> check::Checked {
    let path = root().join(format!("packages/vesper-std/core/src/{module}.ves"));
    let src = std::fs::read_to_string(path).unwrap();
    let mut source = String::new();
    for (start, end, _) in declarations(&src) {
        source.push_str(&src[start..end]);
        source.push('\n');
    }
    source.push_str(program);
    let (_, parsed) = vesper::forge_frontend::parse_compiler_source(&source, false).unwrap();
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    check::check(&parsed.module)
}

#[test]
fn catalog_morph_uses_the_consumed_allocation() {
    use vesper::{fip::FipOp, ir, ir_opt};
    let checked = catalog_check(
        "fip",
        r#"
enum Color { Red(u64), Black(u64) }
@fip fn flip(sink node: Box[Color]) -> Box[Color] eff [] {
    morph sink node {
        Color::Black(n) => Color::Red(n),
        Color::Red(n) => Color::Black(n)
    }
}"#,
    );
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let mut program = ir::lower_world(&checked.world);
    ir_opt::optimize(&checked.world, &mut program).unwrap();
    let mut reuses = 0;
    for block in &program.functions["flip"].blocks {
        for instruction in &block.instructions {
            if let ir::Op::Fip { op, .. } = &instruction.op {
                match op {
                    FipOp::BoxReuse { .. } => reuses += 1,
                    FipOp::BoxNew | FipOp::BoxNewInCaller => panic!("morph allocated a box"),
                }
            }
        }
    }
    assert_eq!(reuses, 1);
}

#[test]
fn catalog_rejects_ownership_and_access_errors() {
    let missing_close = catalog_check(
        "chorus",
        r#"
linear struct Ready {}
linear struct Pending {}
impl Ready {
    fn send(sink self, value: u64) -> Pending { let Ready {} = self; Pending {} }
}
fn run(sink ch: Ready) { send 1 on sink ch; () }
"#,
    );
    assert!(
        missing_close.diagnostics.iter().any(|d| d.code == "E0302"),
        "{:?}",
        missing_close.diagnostics
    );
    for body in [
        "send 1 on sink ch;",
        "recv value from sink ch;",
        "close sink ch;",
    ] {
        let source = format!(
            "copy struct Endpoint {{}}
             impl Endpoint {{
                fn send(in self, value:u64) -> Endpoint {{ Endpoint {{}} }}
                fn recv(in self) -> (u64, Endpoint) {{ (1, Endpoint {{}}) }}
                fn close(in self) {{}}
             }}
             fn run(ch:Endpoint) {{ {body} () }}"
        );
        let borrowed = catalog_check("chorus", &source);
        assert!(
            borrowed.diagnostics.iter().any(|d| d.code == "E0308"),
            "{body}: {:?}",
            borrowed.diagnostics
        );
    }
    let w1c = catalog_check(
        "silicon",
        r#"
copy struct Word { flag: u64 }
impl Word { fn set(self, v: u64) -> Word { Word { flag: v } } }
struct W1C { bits: Word }
impl W1C {
    fn read(in self) -> Word { self.bits }
    fn write(inout self, word: Word) { self.bits = word; }
}
fn run(inout reg: W1C) { modify_reg inout reg { .set = 1 }; }
"#,
    );
    assert!(
        w1c.diagnostics
            .iter()
            .any(|d| d.message.contains("read_for_update")),
        "{:?}",
        w1c.diagnostics
    );
    for fields in ["a: 1", "a: 1, b: p.a"] {
        let source = format!(
            "copy struct Pair {{ a:u64, b:u64 }} fn run(out p:Pair) {{ emplace out p {{ {fields} }}; }}"
        );
        let invalid = catalog_check("mem", &source);
        assert!(
            invalid.diagnostics.iter().any(|d| d.code == "E1595"),
            "{fields}: {:?}",
            invalid.diagnostics
        );
    }
}

#[test]
fn driver_matches_out_place_refusals() {
    let src = std::fs::read_to_string(root().join("packages/vesper-std/core/src/mem.ves")).unwrap();
    let (start, end, _) = declarations(&src)
        .into_iter()
        .find(|(_, _, name)| name == "emplace")
        .unwrap();
    for body in [
        "emplace out p { a: 1, a: 2, b: 3 };",
        "emplace out p[next()] { a: 1, b: 2 };",
    ] {
        let p = Program {
            source: format!("{} fn run() {{ {body} }}", &src[start..end]),
            ..Default::default()
        };
        let reference = rust_expand_program(&p, false);
        assert!(
            matches!(reference, Expansion::Diagnostic { .. }),
            "{body}: {reference:?}"
        );
        assert_eq!(vesper_expand_program(&p, false), reference, "{body}");
    }
}

#[test]
fn driver_matches_on_manuscript_catalog() {
    let mut issues = Vec::new();
    for (module, body, expected) in [
        (
            "core/src/mem",
            "emplace out pkt { magic: f(1, 2), crc: c };",
            "pkt.magic",
        ),
        (
            "core/src/mem",
            "emplace out frame.pkt { a: 1, b: 2 };",
            "frame.pkt.b",
        ),
        (
            "core/src/chorus",
            "send req on sink ch; recv ack from sink ch; close sink ch; ack",
            "(sink ch).close",
        ),
        (
            "core/src/silicon",
            "modify_reg inout spi.ctrl { .baud = 4, .master = flag };",
            ".master",
        ),
        (
            "core/src/fip",
            "morph sink node { Black(l, r) => Red(l, r), Red(x, y) => Black(y, x) }",
            "Box::new",
        ),
        ("core/src/pulse", "par { a() } and { b() }", "Pulse::scope"),
        (
            "core/src/pulse",
            "within 5.ms() { work() } on_timeout { recover() }",
            "Pulse::timed",
        ),
        (
            "verify/src/lib",
            "ghost calc { a * (b + 1) == a * b + a; <= c; } done()",
            "assert",
        ),
        ("verify/src/lib", "ghost calc { a == b; <= c }", "assert"),
        (
            "verify/src/lib",
            "while lo < hi invariant lo <= hi decreases hi - lo { step(); }",
            "loop",
        ),
        (
            "verify/src/lib",
            "while ok invariant valid() { step(); }",
            "loop",
        ),
    ] {
        let path = root().join(format!("packages/vesper-std/{module}.ves"));
        let src = std::fs::read_to_string(path).unwrap();
        let imports: Vec<_> = declarations(&src)
            .into_iter()
            .map(|(start, end, name)| (name, src[start..end].to_owned()))
            .collect();
        let p = Program {
            source: format!("fn run() {{ {body} }}"),
            visible: (0..imports.len()).collect(),
            imports,
            ..Default::default()
        };
        let reference = rust_expand_program(&p, false);
        if let Expansion::Expanded { source, .. } = &reference {
            let parsed = parser::rust_parse(source);
            if expected == "Pulse::timed" {
                // One poll on completion and one forwarded to the enclosing
                // capability from the lexical check clause.
                const COMPLETION_AND_FORWARD: usize = 2;
                assert_eq!(
                    source.matches("Cancel::check()").count(),
                    COMPLETION_AND_FORWARD
                );
            }
            if !parsed.diagnostics.is_empty() || !source.contains(expected) {
                issues.push(format!("{body}: {source} {:?}", parsed.diagnostics));
            }
        } else {
            issues.push(format!("{body}: {reference:?}"));
        }
        let actual = vesper_expand_program(&p, false);
        if actual != reference {
            issues.push(format!("{body}: {actual:?} vs {reference:?}"));
        }
    }
    assert!(issues.is_empty(), "{}", issues.join("\n"));
}

#[test]
fn driver_matches_on_the_import_examples() {
    let (programs, expanded) = check_programs(&import_examples());
    assert!(
        programs == 9 && expanded >= 3,
        "{programs} programs, {expanded} expanded"
    );
}

#[test]
fn driver_matches_on_imported_sugar_test_suites() {
    let mut sources = suite_programs();
    for program in SCOPE_PROGRAMS {
        scope_programs(program, &mut sources);
    }
    let (programs, expanded) = check_programs(&imported_programs(&sources));
    assert!(
        programs > 100 && expanded > 50,
        "{programs} programs, {expanded} expanded"
    );
}

// The hybrid swap's own input writer and word reader (tests/common/sugar_words.rs),
// so the flip gate times the path the hybrid runs.
#[path = "common/sugar_words.rs"]
mod sugar_words;

/// One gate call: the program, its imports and its scopes.
type GateCall<'a> = (
    &'a Program,
    Vec<(&'a str, &'a str)>,
    Vec<&'a [(String, usize)]>,
);

/// One side of the gate: Rust or the module, on one call.
type GateExpand<'a> = dyn Fn(&Program, &[(&str, &str)], &[&[(String, usize)]], bool) + 'a;

/// The flip gate (scripts/ci/flip-gate/sugar.json) for the hybrid's `sugar`
/// swap, with `CHECK_HARNESS_SPEED` set: ABBA epochs (`SUGAR_GATE_EPOCHS`,
/// default 12) over the suite and scope programs, plain and with their
/// declarations moved into imports, with and without tests. The `expand`
/// workload times `rust_expand_sugar` against the swap's path: the input
/// text, the Vesper driver and the words read back into `ExpandedSugar`.
#[test]
fn flip_gate() {
    if std::env::var_os("CHECK_HARNESS_SPEED").is_none() {
        return;
    }
    let epochs: usize = std::env::var("SUGAR_GATE_EPOCHS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(12);
    let set = std::env::var("SUGAR_GATE_SET").unwrap_or_default();
    let mut sources = if set == "scopes" {
        vec![]
    } else {
        suite_programs()
    };
    if set != "suites" {
        for program in SCOPE_PROGRAMS {
            scope_programs(program, &mut sources);
        }
    }
    let mut programs: Vec<Program> = vec![];
    if set != "imported" {
        programs.extend(sources.iter().map(|s| Program::plain(s)));
    }
    if !matches!(set.as_str(), "plain" | "suites" | "scopes") {
        programs.extend(imported_programs(&sources));
    }
    let calls: Vec<GateCall> = programs
        .iter()
        .map(|p| {
            let imports = p
                .imports
                .iter()
                .map(|(a, d)| (a.as_str(), d.as_str()))
                .collect();
            let scopes = p.scope_of.iter().map(|&g| p.groups[g].as_slice()).collect();
            (p, imports, scopes)
        })
        .collect();
    let time = |f: &GateExpand| {
        let start = std::time::Instant::now();
        for (p, imports, scopes) in &calls {
            for include_tests in [true, false] {
                f(p, imports, scopes, include_tests);
            }
        }
        start.elapsed().as_nanos()
    };
    let rust = || {
        time(&|p, imports, scopes, tests| {
            std::hint::black_box(sugar_expand::rust_expand_sugar(
                &p.source, imports, scopes, &p.visible, tests,
            ))
            .ok();
        })
    };
    let vesper = || {
        time(&|p, imports, scopes, tests| {
            let input = sugar_words::input(&p.source, imports, scopes, &p.visible).unwrap();
            let call = vesper_port_abi::HostCall::new()
                .str(&input)
                .word(u64::from(tests))
                .word(0);
            // SAFETY: as `vesper_match`.
            let words =
                unsafe { call.seq(JIT_RUNTIME, |w| sugar().expand_scoped.call(w).unwrap()) };
            std::hint::black_box(sugar_words::decode(&words)).ok();
        })
    };
    // Warm-up, untimed.
    rust();
    vesper();
    if std::env::var_os("SUGAR_GATE_PHASES").is_some() {
        let (mut encode, mut call, mut decode) = (0u128, 0u128, 0u128);
        for (p, imports, scopes) in &calls {
            for tests in [true, false] {
                let t = std::time::Instant::now();
                let input = sugar_words::input(&p.source, imports, scopes, &p.visible).unwrap();
                encode += t.elapsed().as_nanos();
                let t = std::time::Instant::now();
                let host = vesper_port_abi::HostCall::new()
                    .str(&input)
                    .word(u64::from(tests))
                    .word(0);
                // SAFETY: as `vesper_match`.
                let words =
                    unsafe { host.seq(JIT_RUNTIME, |w| sugar().expand_scoped.call(w).unwrap()) };
                call += t.elapsed().as_nanos();
                let t = std::time::Instant::now();
                std::hint::black_box(sugar_words::decode(&words)).ok();
                decode += t.elapsed().as_nanos();
            }
        }
        eprintln!(
            "phases: encode {encode} ns, vesper {call} ns, decode {decode} ns, rust {} ns",
            rust()
        );
    }
    let mut pairs = String::new();
    for _ in 0..epochs {
        let (r1, v1, v2, r2) = (rust(), vesper(), vesper(), rust());
        pairs += &format!(" {}:{}", r1 + r2, v1 + v2);
    }
    eprintln!("expand workload: {} programs", programs.len());
    println!("flip-gate pairs expand{pairs}");
}
