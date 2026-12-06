//! Corpus and compatibility acceptance for the self-hosted front end.
#[path = "fixtures/self_host/driver.rs"]
mod support;
use support::*;
#[path = "common/corpus_shard.rs"]
mod corpus_shard;
use corpus_shard::Shard;

#[derive(Default, Debug)]
struct Tally {
    tokens_matched: usize,
    tokens_rejected: usize,
    cst_matched: usize,
    cst_rejected: usize,
    native: usize,
}

/// Large sources use the JIT for lexing. Every source uses the evaluator
/// and bounded memory adapter for parsing and exact record comparison.
const EVALUATOR_MAX_BYTES: usize = 6 * 1024;

/// Compare every stored record; sample the lexer on the JIT as well.
fn compare(front_end: &str, name: &str, source: &str, native: bool, tally: &mut Tally) {
    let trace = std::env::var_os("SELF_HOST_TRACE").is_some();
    let started = std::time::Instant::now();
    let program = program(front_end, source.as_bytes());
    let checked = started.elapsed();
    let (parsed, cells) = transport(&program);
    let parsed = decode(&parsed);
    assert_flat(source, &cells);
    let lexed = if source.len() > EVALUATOR_MAX_BYTES {
        tally.native += 1;
        jit(&program, "lex_main")
    } else {
        let lexed = evaluate(&program, "lex_main");
        if native {
            assert_eq!(jit(&program, "lex_main"), lexed, "{name}: JIT lexer");
            tally.native += 1;
        }
        lexed
    };
    if trace {
        eprintln!(
            "{name}: check {checked:?}, run {:?}, total {:?}",
            started.elapsed() - checked,
            started.elapsed()
        );
    }
    match seed_tokens(source) {
        Some(expected) => {
            assert_eq!(lexed, Outcome::Digest(expected), "{name}: token stream");
            tally.tokens_matched += 1;
        }
        None => {
            assert!(
                matches!(lexed, Outcome::Error { code, .. } if code == CODE_LEX || code == CODE_LIMIT),
                "{name}: the seed rejects the tokens, the Vesper lexer returned {lexed:?}"
            );
            tally.tokens_rejected += 1;
        }
    }
    match (seed_cst(source), parsed) {
        (Some(expected), Outcome::Digest(actual)) => {
            assert_eq!(actual, expected, "{name}: CST shape");
            tally.cst_matched += 1;
        }
        (Some(_), Outcome::Error { code, at }) => {
            panic!(
                "{name}: seed parses cleanly but the Vesper parser failed with code {code} at {at}"
            );
        }
        (None, Outcome::Error { code, .. }) => {
            let diagnostics = vesper::parser::parse(source).diagnostics;
            let diagnostic_code = match code {
                1 => "E0001",
                5 => "E0003",
                _ => "E0002",
            };
            if code == CODE_LIMIT {
                assert!(
                    diagnostics.iter().any(|d| d.code == diagnostic_code),
                    "{name}: {diagnostics:?}"
                );
            } else {
                assert_eq!(
                    diagnostics[0].code, diagnostic_code,
                    "{name}: diagnostic code"
                );
            }
            assert_ne!(
                code, CODE_OVERFLOW,
                "{name}: arithmetic overflow in the parser"
            );
            tally.cst_rejected += 1;
        }
        (None, Outcome::Digest(_)) => {
            panic!("{name}: the seed reports diagnostics but the Vesper parser returned a tree")
        }
    }
}

/// Every repository source, including crate, bootstrap and editor fixtures
/// and all parser sources, on four workers. The lexer also runs on the JIT
/// for every fourth source and every source above EVALUATOR_MAX_BYTES.
#[test]
fn differential_over_repository_sources() {
    let shard = Shard::from_environment();
    let started = std::time::Instant::now();
    let front_end = std::sync::Arc::new(read_front_end());
    let files = fixtures();
    for own in FRONT_END {
        assert!(files.contains(&root().join(own)), "{own}");
    }
    let (selected, expected) = on_big_stack(move || {
        // Keep the original full-corpus coverage floors on every shard. The cheap
        // seed classifies all inputs; the evaluator/JIT compares only this shard.
        let mut coverage = Tally::default();
        let mut expected = Tally::default();
        for (i, path) in files.iter().enumerate() {
            let source = std::fs::read_to_string(path).unwrap();
            let tokens = seed_tokens(&source).is_some();
            let cst = seed_cst(&source).is_some();
            let native = source.len() > EVALUATOR_MAX_BYTES || i % 4 == 0;
            coverage.tokens_matched += usize::from(tokens);
            coverage.cst_matched += usize::from(cst);
            coverage.native += usize::from(native);
            if shard.contains(i) {
                expected.tokens_matched += usize::from(tokens);
                expected.tokens_rejected += usize::from(!tokens);
                expected.cst_matched += usize::from(cst);
                expected.cst_rejected += usize::from(!cst);
                expected.native += usize::from(native);
            }
        }
        assert!(files.len() >= 363, "{}", files.len());
        assert!(coverage.tokens_matched >= 100, "{coverage:?}");
        assert!(coverage.cst_matched >= 50, "{coverage:?}");
        assert!(coverage.native >= 50, "{coverage:?}");
        let selected: Vec<_> = files
            .into_iter()
            .enumerate()
            .filter(|(i, _)| shard.contains(*i))
            .collect();
        (selected, expected)
    });
    let files = std::sync::Arc::new(selected);
    // Take the next case as each worker finishes, avoiding a long final worker.
    let next = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    const WORKERS: usize = 4;
    let workers: Vec<_> = (0..WORKERS)
        .map(|_| {
            let front_end = front_end.clone();
            let files = files.clone();
            let next = next.clone();
            std::thread::Builder::new()
                .stack_size(512 << 20)
                .spawn(move || {
                    let mut tally = Tally::default();
                    loop {
                        let slot = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((i, path)) = files.get(slot) else {
                            break;
                        };

                        let source = std::fs::read_to_string(path).unwrap();
                        let name = path.strip_prefix(root()).unwrap().display().to_string();
                        compare(&front_end, &name, &source, i % 4 == 0, &mut tally);
                    }
                    tally
                })
                .unwrap()
        })
        .collect();
    let mut tally = Tally::default();
    for worker in workers {
        let t = worker.join().expect("worker");
        tally.tokens_matched += t.tokens_matched;
        tally.tokens_rejected += t.tokens_rejected;
        tally.cst_matched += t.cst_matched;
        tally.cst_rejected += t.cst_rejected;
        tally.native += t.native;
    }
    assert_eq!(tally.tokens_matched, expected.tokens_matched);
    assert_eq!(tally.tokens_rejected, expected.tokens_rejected);
    assert_eq!(tally.cst_matched, expected.cst_matched);
    assert_eq!(tally.cst_rejected, expected.cst_rejected);
    assert_eq!(tally.native, expected.native);
    eprintln!(
        "corpus shard {}/{}: {} sources, {tally:?}, {:?}",
        shard.index,
        shard.total,
        files.len(),
        started.elapsed()
    );
}

/// What the Vesper front end must report for a hand-written input.
#[derive(Debug, Clone, Copy)]
enum Expect {
    /// The seed accepts it and both phases must match the seed.
    Seed,
    /// The seed lexes it but reports a parse diagnostic: tokens must match
    /// and the parser must fail with this code.
    ParseError(i64),
    /// The seed rejects the tokens: the lexer must fail at this offset.
    LexError(i64),
}

fn check_case(front_end: &str, source: &str, expect: Expect) {
    let program = program(front_end, source.as_bytes());
    let lexed = evaluate(&program, "lex_main");
    let parsed = evaluate(&program, "parse_tree_main");
    let tokens = seed_tokens(source);
    let cst = seed_cst(source);
    match expect {
        Expect::Seed => {
            assert_eq!(lexed, Outcome::Digest(tokens.expect(source)), "{source}");
            assert_eq!(parsed, Outcome::Digest(cst.expect(source)), "{source}");
        }
        Expect::ParseError(code) => {
            assert_eq!(lexed, Outcome::Digest(tokens.expect(source)), "{source}");
            assert!(cst.is_none(), "the seed accepts {source}");
            assert!(
                matches!(parsed, Outcome::Error { code: c, .. } if c == code),
                "{source}: {parsed:?}"
            );
        }
        Expect::LexError(at) => {
            assert!(tokens.is_none(), "the seed lexes {source}");
            assert_eq!(lexed, Outcome::Error { code: CODE_LEX, at }, "{source}");
            assert_eq!(parsed, Outcome::Error { code: CODE_LEX, at }, "{source}");
        }
    }
}

/// `fn f(x: i64) -> bool { <prefix * n><atom> }`.
fn deep(prefix: &str, n: usize, atom: &str) -> String {
    format!("fn f(x: i64) -> bool {{ {}{atom} }}", prefix.repeat(n))
}

/// `fn f(x: i64) -> i64 { ((...1...)) }` with `n` parentheses.
fn deep_parens(n: usize) -> String {
    format!(
        "fn f(x: i64) -> i64 {{ {}1{} }}",
        "(".repeat(n),
        ")".repeat(n)
    )
}

/// `fn f(x: i64) -> i64 { <head><tail * n> }`.
fn chain(head: &str, tail: &str, n: usize) -> String {
    format!("fn f(x: i64) -> i64 {{ {head}{} }}", tail.repeat(n))
}

/// Lexical edge cases, literal checks, typed errors and the unsupported
/// subset, each against the seed.
#[test]
fn edge_cases_and_typed_errors() {
    // This fixed suite runs once, while the repository corpus is partitioned.
    if Shard::from_environment().index != 0 {
        return;
    }
    on_big_stack(|| {
        let front_end = read_front_end();
        let cases: &[(&str, Expect)] = &[
            (
                "effect alias PublicRow = [Leaf, Empty, label: E[u8]]; effect alias Empty = []; effect alias Leaf = [Fail[fn(u8) -> u8 eff [E]]]; fn example[r: eff](f: fn(u8) -> u8 eff [Leaf]) eff [PublicRow | r] {}",
                Expect::Seed,
            ),
            (
                "fn f() { with model First { with model Second { g() }; } let x = with model Third { h() }; x }",
                Expect::Seed,
            ),
            (
                "fn projected(x: [Wrap[u8] as Convert[bool]]::Output) -> [X as Convert[u8]]::Output { x }",
                Expect::Seed,
            ),
            (
                "fn forward[r: eff](x: u8) eff [r] { Box[T]::new(x); Buffer[@16]::make[u8](x); f[eff r](x); f[eff [E | r]](x); (x)[r](); }",
                Expect::Seed,
            ),
            (
                "fn f() { let A { item: B { n, .. }, .. } = source; match source { A { .. } => x } }",
                Expect::Seed,
            ),
            (
                "fn f() { if let Some(mut x) = option { x = 42; x } else { 0 }; while let A { field: Some(mut x), .. } = value { x = 42; } }",
                Expect::Seed,
            ),
            // Slice intervals (#887): closed and open bounds, on places and
            // on any operand when the upper bound is written.
            (
                "fn f(s: Slice[u8], a: u64, b: u64) { s[a..b]; s[a +% 1..b]; s[a..]; s[..b]; s[..]; }",
                Expect::Seed,
            ),
            (
                "fn f(w: W, a: u64) { w.s[a..]; (w.s)[..]; ((w).s)[a..]; T::s[..]; g()[a..a +% 1]; g()[..a]; s[a..][..1]; }",
                Expect::Seed,
            ),
            (
                "fn f(s: Slice[u8]) { s[0..1]; s[1..]; s[0x0..2]; }",
                Expect::Seed,
            ),
            (
                "fn f(a: u64) { g()[a..]; }",
                Expect::ParseError(CODE_EXPECTED),
            ),
            (
                "fn f(s: S) { s[0][..]; }",
                Expect::ParseError(CODE_EXPECTED),
            ),
            (
                "fn f(a: u8, b: u8) -> u8 { a +% b *% 4 -% 1 }",
                Expect::Seed,
            ),
            (
                "fn f(a: u8, n: i64) -> u8 { a <<% n +% 1 >>% 9 }",
                Expect::Seed,
            ),
            (
                "fn f(x: i64) -> u16 { -x as% u8 :> u16 +% 3 as? u16 as| u16 }",
                Expect::Seed,
            ),
            (
                "fn f(a: u8, b: u8) -> u8 { a +| b *| 4 -| 1 }",
                Expect::Seed,
            ),
            (r"fn f() { 'λ'; b'\xFF'; '\u{1F642}'; b'\'' }", Expect::Seed),
            ("fn f() { 'ab'; }", Expect::LexError(9)),
            ("fn f() { b'λ'; }", Expect::LexError(9)),
            (r"fn f() { b'\u{65}'; }", Expect::LexError(9)),
            (
                "fn f() { 0xff_u8; -128i8; 1u128; 3isize; 1f32; 1.5e-2f64; }",
                Expect::Seed,
            ),
            // Longest-match numbers: floats, exponents, radices and separators.
            ("fn f() -> f64 { 1.5e3 + 2e-4 + 3.25E+2 }", Expect::Seed),
            ("fn f() -> f64 { 1_000.5_00e-0_3 }", Expect::Seed),
            ("fn f() -> u64 { 0B10_10 + 0o7_6 }", Expect::Seed),
            (r##"fn f() { r#"λ\n"# }"##, Expect::Seed),
            ("fn f() { \"\"\"\n  \"line\"\\n\n  \"\"\" }", Expect::Seed),
            (r#"fn f() { "\0\xE9\u{1F642}\'" }"#, Expect::Seed),
            (
                "fn f(x: u64) { x |= 1; x &= 3; x ^= 2; x <<= 1; x >>= 3; }",
                Expect::Seed,
            ),
            ("fn f() -> u64 { region r(cap = 4096) { 1 } }", Expect::Seed),
            (
                "fn f(x: u64) -> u64 { f64::from_bits(x).to_bits() }",
                Expect::Seed,
            ),
            (
                r#"fn f() { let bytes = b"A\xFF\0"; bytes.len(); }"#,
                Expect::Seed,
            ),
            (
                "fn f(a: Option[u64], b: Option[u64]) { a ?? b ?? 1u64; a !? 7u8; }",
                Expect::Seed,
            ),
            (
                "fn f(inout s: Slice[u8], i: u64) -> (u8, bool) { (s[?i] ?? 0u8, s[?i +% 1] = 9u8) }",
                Expect::Seed,
            ),
            ("fn f(x: u64) { while x != 0 { x -= 1; } () }", Expect::Seed),
            (
                "copy struct S { copy f: copy fn() -> u64 } fn g[T: copy + Ord](x: T) -> T { x }",
                Expect::Seed,
            ),
            (
                "fn f(x: Option[u64]) { if let Some(x) = x { x } else { 0 } }",
                Expect::Seed,
            ),
            (
                "fn f(x: Option[u64]) { while let Some(x) = x { sink_it(x); } }",
                Expect::Seed,
            ),
            (
                "fn f(x: Option[u64]) -> u64 { let mut Some(y): Option[u64] = x else { return 0; }; y }",
                Expect::Seed,
            ),
            (
                "fn f() { handle Ask in { 1 } with { ask(k) => k(2), } }",
                Expect::Seed,
            ),
            (
                "fn f() -> u64 { 0x_ff + 0XAB_cd + 1_000 + 007 }",
                Expect::Seed,
            ),
            (
                "fn f() -> u64 { 18446744073709551615 + 0xffffffffffffffff }",
                Expect::Seed,
            ),
            // `1.x` is an integer, a dot and a field name; `1e` an int and a name.
            ("fn f(x: i64) -> i64 { 1.x }", Expect::Seed),
            // Tensor shapes, dimension parameters and wire structs (§28.2).
            (
                "wire struct H { a: u32 }\nfn f[M: dim, N: dim](x: Tensor[f32, [M, N * 4, 128]]) -> Tensor[f32, [N, M]] { Tensor::reshape[[N, M]](x) }",
                Expect::Seed,
            ),
            ("fn f() -> i64 { 1e }", Expect::ParseError(CODE_EXPECTED)),
            // Nested block comments, line comments and every trivia byte.
            ("/* a /* b */ c */ fn f() {}\t\r\n\x0c// end", Expect::Seed),
            // Two-byte punctuation and keywords versus identifiers.
            (
                "fn f(inout x: i64, y: i64) { x += 1; x -= y; x *= 2; x /= 3; x %= 4; }",
                Expect::Seed,
            ),
            (
                "fn selfish(iff: bool, inn: bool) -> bool { iff && inn || !iff != inn }",
                Expect::Seed,
            ),
            ("fn f() -> String { \"a\\n\\t\\\"\\\\/ é\" }", Expect::Seed),
            ("fn f() -> i64 { region r(1073741824) { 1 } }", Expect::Seed),
            // Literal checks the seed performs after lexing. The seed takes
            // literals up to `u128::MAX` since #1244; this (Stage 1, guarded)
            // front end stops at `u64::MAX`, so the cases are past both.
            (
                "fn f() -> u128 { 340282366920938463463374607431768211456 }",
                Expect::ParseError(CODE_INVALID),
            ),
            (
                "fn f() -> u128 { 0x100000000000000000000000000000000 }",
                Expect::ParseError(CODE_INVALID),
            ),
            ("fn f() -> u64 { 0x_ }", Expect::ParseError(CODE_INVALID)),
            (
                "fn f() -> String { \"\\q\" }",
                Expect::ParseError(CODE_INVALID),
            ),
            (
                "fn f() -> String { \"a\nb\" }",
                Expect::ParseError(CODE_INVALID),
            ),
            (
                "fn f() -> i64 { region r(0) { 1 } }",
                Expect::ParseError(CODE_INVALID),
            ),
            (
                "fn f() -> i64 { region r(1073741825) { 1 } }",
                Expect::ParseError(CODE_INVALID),
            ),
            // Syntax errors fail instead of recovering.
            (
                "fn f() -> i64 { let x = 1 x }",
                Expect::ParseError(CODE_EXPECTED),
            ),
            (
                "fn f() -> i64 { match 1 { 1 => 2 3 => 4 } }",
                Expect::ParseError(CODE_EXPECTED),
            ),
            (
                "fn f() { a::b @@ @ -> => == $ }",
                Expect::ParseError(CODE_EXPECTED),
            ),
            // Nesting the seed accepts, and nesting past its 128-level
            // descent limit, which must be a typed Limit here.
            (&deep("!", 40, "true"), Expect::Seed),
            (&deep("!", 200, "true"), Expect::ParseError(CODE_LIMIT)),
            (&chain("1", " + 1", 200), Expect::ParseError(CODE_LIMIT)),
            (&chain("x", ".y", 200), Expect::ParseError(CODE_LIMIT)),
            (&deep_parens(60), Expect::ParseError(CODE_LIMIT)),
            (&deep_parens(20), Expect::Seed),
            // Lexical errors carry the offending offset.
            ("fn f() { ` }", Expect::LexError(9)),
            (r#"fn f() { b"λ"; }"#, Expect::LexError(9)),
            (r#"fn f() { b"\u{41}"; }"#, Expect::LexError(9)),
            ("fn f() { \"open }", Expect::LexError(9)),
            ("fn f() {} /* open", Expect::LexError(10)),
            ("fn f() { \"\\\n\" }", Expect::LexError(9)),
            ("fn \u{e9}() {}", Expect::LexError(3)),
            // Syntax outside the supported subset.
            (
                "trait Score {\n    fn score(in self) -> i64;\n}",
                Expect::Seed,
            ),
            (
                "struct P {\n    x: i64\n}\nmodel ByX: Score for P {\n    fn score(in self) -> i64 {\n        self.x\n    }\n}",
                Expect::Seed,
            ),
            (
                "struct P {\n    x: i64\n}\nimpl Score for P {\n    fn score(in self) -> i64 {\n        self.x\n    }\n}",
                Expect::Seed,
            ),
            ("fn f() -> String { \"\\u{41}\" }", Expect::Seed),
            ("fn f[T](x: T) -> T::Out { x }", Expect::Seed),
            // Item-level imports (lane F0, #873; #880) and `pub` items.
            (
                "use @scope/pkg-2::module::{a, B as c,};\nuse self::module::item;\nfn f() {}",
                Expect::Seed,
            ),
            (
                "pub use super::super::m::Item as Alias; use @std::io::{print}; use self::effect::{handle, copy as c};",
                Expect::Seed,
            ),
            (
                "pub fn f() {} pub struct S { pub x: i64, pub copy y: i64, pub: i64 } pub copy enum E { A } pub effect Ask { fn ask() -> i64; } impl S { pub fn g(in self) -> i64 { 1 } }",
                Expect::Seed,
            ),
            // Test-only declarations, which a default parse skips.
            (
                "use @vesper-std/fmt::{print};\ntest {\n    use self::m::{x};\n    fn t() -> bool { { true } }\n}\nfn f() {}",
                Expect::Seed,
            ),
            (
                "fn f() {} test { fn t() {}",
                Expect::ParseError(CODE_EXPECTED),
            ),
            // Every scalar type name is a type argument, not an effect row.
            (
                "fn f(x: i128) -> Option[i128] { Some(-x) } fn g(x: Pair[u16, usize]) -> Map[i8, u128] { x }",
                Expect::Seed,
            ),
            ("use self;", Expect::ParseError(CODE_EXPECTED)),
            ("use self::{};", Expect::ParseError(CODE_EXPECTED)),
            ("use self::m::1;", Expect::ParseError(CODE_EXPECTED)),
            ("use self::m::x as 2;", Expect::ParseError(CODE_EXPECTED)),
            ("use self::m::x", Expect::ParseError(CODE_EXPECTED)),
            ("use std::io::print;", Expect::ParseError(CODE_EXPECTED)),
            (
                "pub effect alias R = [];",
                Expect::ParseError(CODE_EXPECTED),
            ),
            (
                "fn f[e: eff](x: (i64, i64), i: i64) -> i64 eff [Fail[RuntimeError] | e] { x[i] }",
                Expect::Seed,
            ),
        ];
        for (source, expect) in cases {
            check_case(&front_end, source, *expect);
        }
    });
}
