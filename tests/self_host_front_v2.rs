//! Self-hosting SH0 lane 7 (#1129): the front end v2 in
//! `packages/vesper-front` against the Rust parser's core CST profile. The
//! Vesper package is compiled once as optimized native code, and its `parse_tables` entry runs on each source. Its result rows (see
//! `packages/vesper-front/src/lib.ves`) must equal the same rows read off
//! the rowan tree and diagnostics of the Rust parser: every CST token's
//! kind, range and parent node, every node's kind, parent and range, and
//! every diagnostic's code, message and span.
//!
//! The corpus is every `.ves` file in the repository, the source strings of
//! the parser test suites (`crates/vesper-syntax/tests`,
//! `tests/self_host_parse.rs`), hand-written limit cases (depth, diagnostic,
//! token and source-size limits) and a fuzzed corpus of edited repository
//! sources and token soup from a fixed seed. `parse_tables_with_limits` is
//! compared with `parse_with_limits` under explicit limits.
#[path = "common/frozen_rust.rs"]
mod frozen_rust;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use vesper::{check, native, packages};
use vesper_syntax::{parser, recovery};

const PACKAGE: &str = "packages/vesper-front";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// One parse, as rows. Tokens: kind, start, end, parent. Nodes: kind,
/// parent (the node count for the root), start, end. Diagnostics: code
/// number, start, end, message.
#[derive(Debug, PartialEq, Eq, Default)]
struct Tables {
    tokens: Vec<[u64; 4]>,
    nodes: Vec<[u64; 4]>,
    diagnostics: Vec<(u64, u64, u64, String)>,
}

/// The Rust parser's CST and diagnostics as rows.
fn rust_tables(source: &str) -> Tables {
    parse_rows(&parser::parse_core_cst(source))
}

/// The core CST profile with limits as rows: an `Err(LexLimit)` is no tokens or nodes
/// and one E0003 at 0..0 with the limit's text (`parse_tables_with_limits`).
fn rust_tables_with_limits(source: &str, limits: parser::ParseLimits) -> Tables {
    match parser::parse_core_cst_with_limits(source, limits) {
        Ok(parse) => parse_rows(&parse),
        Err(limit) => Tables {
            diagnostics: vec![(3, 0, 0, limit.to_string())],
            ..Tables::default()
        },
    }
}

fn parse_rows(parse: &parser::Parse) -> Tables {
    tree_rows(&parse.syntax(), &parse.diagnostics)
}

fn tree_rows(
    syntax: &parser::SyntaxNode,
    diagnostics: &[vesper_syntax::ast::Diagnostic],
) -> Tables {
    let mut t = Tables::default();
    fn walk(node: &parser::SyntaxNode, parent: u64, t: &mut Tables) {
        let id = t.nodes.len() as u64;
        let range = node.text_range();
        t.nodes.push([
            u64::from(node.kind().0),
            parent,
            u64::from(u32::from(range.start())),
            u64::from(u32::from(range.end())),
        ]);
        for child in node.children_with_tokens() {
            if let Some(n) = child.as_node() {
                walk(n, id, t);
            } else if let Some(tok) = child.as_token() {
                let r = tok.text_range();
                t.tokens.push([
                    u64::from(tok.kind().0),
                    u64::from(u32::from(r.start())),
                    u64::from(u32::from(r.end())),
                    id,
                ]);
            }
        }
    }
    walk(syntax, u64::MAX, &mut t);
    let count = t.nodes.len() as u64;
    t.nodes[0][1] = count;
    for d in diagnostics {
        let code = match d.code.as_str() {
            "E0001" => 1,
            "E0002" => 2,
            "E0003" => 3,
            "E0220" => 220,
            "E0222" => 222,
            other => panic!("unexpected parser code {other}"),
        };
        t.diagnostics.push((
            code,
            d.span.start as u64,
            d.span.end as u64,
            d.message.clone(),
        ));
    }
    t
}

/// The compiled front end. `WordFunction` holds the JIT module.
struct Front {
    tables: native::WordFunction,
    with_limits: native::WordFunction,
    counts: native::WordFunction,
    lex: native::WordFunction,
    editor: native::WordFunction,
    surface: native::WordFunction,
    usage_modes: native::WordFunction,
    template: native::WordFunction,
    macros: native::WordFunction,
}

fn front() -> &'static Front {
    static FRONT: OnceLock<Front> = OnceLock::new();
    FRONT.get_or_init(|| {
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
        Front {
            tables: compile("parse_tables"),
            with_limits: compile("parse_tables_with_packed_limits"),
            counts: compile("parse_counts"),
            lex: compile("lex_count"),
            editor: compile("parse_editor_tables"),
            surface: compile("parse_surface_tables"),
            usage_modes: compile("usage_mode_migration_bytes"),
            template: compile("parse_template_tables"),
            macros: compile("macro_source_tables"),
        }
    })
}

/// The JIT's sequence runtime, for `HostCall` to free returned sequences.
const JIT_RUNTIME: vesper_port_abi::SeqRuntime = {
    extern "C" fn new(cap: i64, stride: i64) -> i64 {
        vesper::seq::native_runtime::vesper_seq_new(cap as u64, stride as u64) as i64
    }
    extern "C" fn free(handle: i64) -> i64 {
        vesper::seq::native_runtime::vesper_seq_free(handle as u64) as i64
    }
    vesper_port_abi::SeqRuntime { new, free }
};

/// Calls an entry taking one `in Str` and returning a word.
fn call(f: &native::WordFunction, source: &str) -> u64 {
    vesper_port_abi::HostCall::new()
        .str(source)
        .with_words(|w| {
            // SAFETY: the entry takes one `in Str`, which `HostCall` passes as
            // the address of its three words for the call.
            unsafe { f.call(w) }.unwrap()
        })
}

/// Calls an entry taking an `in Str` and then `extra` words, returning a
/// `ChunkSeq[u64]`.
fn call_words(f: &native::WordFunction, source: &str, extra: &[u64]) -> Vec<u64> {
    let call = extra
        .iter()
        .fold(vesper_port_abi::HostCall::new().str(source), |c, &w| {
            c.word(w)
        });
    // SAFETY: the entry takes an `in Str` (passed as the address of its
    // three words) and `extra.len()` `u64` words, and returns a live
    // sequence of the JIT runtime holding `u64`s, which `HostCall` copies
    // and frees.
    unsafe { call.seq(JIT_RUNTIME, |w| f.call(w).unwrap()) }
}

fn vesper_tables(source: &str) -> Tables {
    tables_from_words(&call_words(&front().tables, source, &[]))
}

/// `parse_tables_with_limits` with the source, token and diagnostic limits.
fn vesper_tables_with_limits(source: &str, limits: parser::ParseLimits) -> Tables {
    // Native word functions take at most three words, so the token and
    // diagnostic limits share one (`parse_tables_with_packed_limits`).
    let counts = limits.max_tokens as u64 | (limits.max_diagnostics as u64) << 32;
    let words = call_words(
        &front().with_limits,
        source,
        &[limits.max_source_bytes as u64, counts],
    );
    tables_from_words(&words)
}

fn tables_from_words(words: &[u64]) -> Tables {
    let mut at = 0;
    let t = tables_at(words, &mut at);
    assert_eq!(at, words.len(), "trailing result words");
    t
}

/// The `parse_tables` rows at `words[*at..]`; advances `at` past them.
fn tables_at(words: &[u64], at: &mut usize) -> Tables {
    let (leaves, nodes, diags) = (
        words[*at] as usize,
        words[*at + 1] as usize,
        words[*at + 2] as usize,
    );
    let mut i = *at + 3;
    let mut t = Tables::default();
    for n in 0..leaves + nodes {
        let r = [words[i], words[i + 1], words[i + 2], words[i + 3]];
        i += 4;
        if n < leaves {
            t.tokens.push(r);
        } else {
            t.nodes.push(r);
        }
    }
    for _ in 0..diags {
        let (code, start, end, len) = (words[i], words[i + 1], words[i + 2], words[i + 3] as usize);
        i += 4;
        let bytes: Vec<u8> = words[i..i + len].iter().map(|&b| b as u8).collect();
        i += len;
        t.diagnostics.push((
            code,
            start,
            end,
            String::from_utf8(bytes).expect("UTF-8 message"),
        ));
    }
    *at = i;
    t
}

/// The first difference between two parses, for the failure message.
fn first_difference(source: &str, rust: &Tables, vesper: &Tables) -> String {
    let around = |at: u64| {
        let at = (at as usize).min(source.len());
        let mut lo = at.saturating_sub(40);
        while !source.is_char_boundary(lo) {
            lo -= 1;
        }
        let mut hi = (at + 40).min(source.len());
        while !source.is_char_boundary(hi) {
            hi += 1;
        }
        format!("{:?}", &source[lo..hi])
    };
    for (i, (r, v)) in rust.tokens.iter().zip(&vesper.tokens).enumerate() {
        if r != v {
            return format!("token {i}: rust {r:?}, vesper {v:?} near {}", around(r[1]));
        }
    }
    if rust.tokens.len() != vesper.tokens.len() {
        return format!(
            "token count: rust {}, vesper {}",
            rust.tokens.len(),
            vesper.tokens.len()
        );
    }
    for (i, (r, v)) in rust.nodes.iter().zip(&vesper.nodes).enumerate() {
        if r != v {
            return format!("node {i}: rust {r:?}, vesper {v:?} near {}", around(r[2]));
        }
    }
    if rust.nodes.len() != vesper.nodes.len() {
        return format!(
            "node count: rust {}, vesper {}",
            rust.nodes.len(),
            vesper.nodes.len()
        );
    }
    for (i, (r, v)) in rust.diagnostics.iter().zip(&vesper.diagnostics).enumerate() {
        if r != v {
            return format!(
                "diagnostic {i}: rust {r:?}, vesper {v:?} near {}",
                around(r.1)
            );
        }
    }
    format!(
        "diagnostic count: rust {:?}, vesper {:?}",
        rust.diagnostics, vesper.diagnostics
    )
}

/// Compares one source; returns the difference, if any.
fn compare(source: &str) -> Option<String> {
    let rust = rust_tables(source);
    let vesper = vesper_tables(source);
    (rust != vesper).then(|| first_difference(source, &rust, &vesper))
}

#[test]
fn generator_syntax_matches_the_rust_cst() {
    for source in [
        "pub affine gen fn values() -> i64 { yield 1; }",
        "gen fn children() -> i64 { yield 1; } gen fn f() -> i64 { yield from children(); }",
        "fn f() { let g = gen -> i64 { yield 1; }; let mut g = g; for n in inout g { n; } }",
        "copy struct Holder { value: i64 } impl Holder { pub gen fn one(in self) -> i64 { yield self.value; } }",
        "fn gen() -> i64 { let yield = 1; yield }",
        "fn yield(x: i64) -> i64 { x } gen fn f() -> (i64, i64) { yield (1, 2); }",
        "fn f() { yield 1; }",
        "gen fn f() -> i64 { return 1; }",
        "gen fn f() { let call = || { yield; }; }",
        "gen fn f() { handle Ping in { yield; } with { ping(k) => k(()), } }",
        // A parameter without a type cannot be captured (E0002 at the parameter).
        "gen fn values(low: i64, high: i64, middle",
        "gen fn f(x, y: i64) -> i64 { yield y; }",
        "gen fn f(a: i64, x) -> i64 { yield a; } fn g() -> i64 { 0 }",
        "gen fn f(self) -> i64 { yield 1; }",
        "copy struct H { v: i64 } impl H { gen fn one(self, n) -> i64 { yield self.v; } }",
        "copy struct H { v: i64 } impl H { gen fn one(self) -> i64 { yield self.v; } }",
        "copy gen fn f(x) -> i64 { yield 1; }",
    ] {
        let difference = compare(source);
        assert!(difference.is_none(), "{source}: {difference:?}");
        let difference = compare_surface(source, sugar_limits(), true);
        assert!(difference.is_none(), "{source}: {difference:?}");
    }
}

/// Every `.ves` file under the repository root, sorted.
fn repository_sources() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() {
                if !matches!(
                    name.to_str(),
                    Some("target" | ".git" | "node_modules" | "bazel-out")
                ) && !name.to_string_lossy().starts_with("bazel-")
                {
                    walk(&path, out);
                }
            } else if path.extension().is_some_and(|e| e == "ves") {
                out.push(path);
            }
        }
    }
    let mut out = vec![];
    walk(&root(), &mut out);
    // The frozen Rust parser reads neither the generator forms nor the value
    // enum members as Vesper's does (common/frozen_rust.rs).
    out.retain(|path| {
        !std::fs::read_to_string(path).is_ok_and(|text| frozen_rust::frozen_rust_gap(&text))
    });
    out.sort();
    out
}

fn under_bazel() -> bool {
    std::env::var_os("TEST_SRCDIR").is_some()
}

#[test]
fn test_blocks_match_the_rust_parser() {
    for source in [
        "test { fn example() -> bool { true } } fn main() {}",
        "test /* comment */ { fn break() {} } fn f() { loop { break; } }",
        "test { @case(edge((2 + 3))) fn probe(value: i64) {} } pub @case(simple(7)) fn input(n: i64) {}",
        "@case fn missing() {} @case(wrong()) struct Wrong {}",
        "pub @derive(Eq, Hash,) @derive(Ord) copy struct Key[T] { value: T }",
        "@derive() struct Empty {} @derive(Eq, Eq, Other) enum Wrong { A }",
        "@export(abi 3 options) @export(vsys Lib isolated(mpk)); pub fn read() {}",
        "@export fn missing() {}",
        "test { fn open() {",
    ] {
        if let Some(difference) = compare(source) {
            panic!("{source}: {difference}");
        }
        if let Some(difference) = compare_editor(source, recovery::Limits::default()) {
            panic!("{source} (editor): {difference}");
        }
    }
}

/// Every repository `.ves` file gives the same CST and diagnostics.
#[test]
fn repository_sources_match_the_rust_parser() {
    let files = repository_sources();
    // Bazel sees the declared `.ves` files of the root package only.
    let floor = if under_bazel() { 300 } else { 800 };
    assert!(files.len() >= floor, "{} sources", files.len());
    let mut failures = vec![];
    for path in &files {
        let Ok(source) = std::fs::read_to_string(path) else {
            continue;
        };
        if let Some(d) = compare(&source) {
            failures.push(format!(
                "{}: {d}",
                path.strip_prefix(root()).unwrap_or(path).display()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} sources differ:\n{}",
        failures.len(),
        files.len(),
        failures.join("\n")
    );
}

/// Compare both CST front ends over a grid of explicit limits: out of range (`Err` from the preflight), an oversized source,
/// token and diagnostic caps below and above the corpus, and the hard
/// ceilings the formatter uses. Sources: a sample of repository files and
/// the limit cases.
#[test]
fn explicit_limits_match_parse_with_limits() {
    let files = repository_sources();
    let mut sources: Vec<String> = files
        .iter()
        .step_by(17)
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect();
    sources.push("`".repeat(300));
    sources.push(format!("fn f() {{ {} }}", "let = ;".repeat(200)));
    sources.push("a ".repeat(70000));
    sources.push(format!("fn f() {{ {} }}", "x;".repeat(70000)));
    sources.push("a".repeat((1 << 20) + 1));
    sources.push(String::new());
    let mut failures = vec![];
    for (bytes, tokens, diagnostics) in [
        (1 << 20, 65_536, 128),
        (8 << 20, 262_144, 1),
        (8 << 20, 262_144, 1024),
        (8 << 20, 1, 1024),
        (8 << 20, 7, 3),
        (100, 65_536, 128),
        (0, 65_536, 128),
        ((8 << 20) + 1, 65_536, 128),
        (1 << 20, 0, 128),
        (1 << 20, 262_145, 128),
        (1 << 20, 65_536, 0),
        (1 << 20, 65_536, 1025),
    ] {
        let limits = parser::ParseLimits {
            max_source_bytes: bytes,
            max_tokens: tokens,
            max_diagnostics: diagnostics,
            ..parser::ParseLimits::default()
        };
        for (i, source) in sources.iter().enumerate() {
            let rust = rust_tables_with_limits(source, limits);
            let vesper = vesper_tables_with_limits(source, limits);
            if rust != vesper {
                failures.push(format!(
                    "{limits:?} source {i}: {}",
                    first_difference(source, &rust, &vesper)
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The string literals of a Rust test file that look like Vesper sources.
fn rust_string_literals(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'\'' {
            // A char literal or a lifetime: skip `'x'` and `'\x'` forms.
            if bytes.get(i + 2) == Some(&b'\'') {
                i += 3;
                continue;
            }
            if bytes.get(i + 1) == Some(&b'\\')
                && let Some(end) = text[i + 2..].find('\'')
            {
                i += end + 3;
                continue;
            }
            i += 1;
            continue;
        }
        if c == b'r'
            && matches!(bytes.get(i + 1), Some(b'#' | b'"'))
            && !bytes[i.saturating_sub(1)].is_ascii_alphanumeric()
        {
            let mut j = i + 1;
            let mut hashes = 0;
            while bytes.get(j) == Some(&b'#') {
                hashes += 1;
                j += 1;
            }
            if bytes.get(j) == Some(&b'"') {
                let close = format!("\"{}", "#".repeat(hashes));
                if let Some(end) = text[j + 1..].find(&close) {
                    out.push(text[j + 1..j + 1 + end].to_owned());
                    i = j + 1 + end + close.len();
                    continue;
                }
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            let mut j = i + 1;
            let mut s = String::new();
            let mut ok = true;
            while j < bytes.len() && bytes[j] != b'"' {
                if bytes[j] == b'\\' {
                    let e = bytes.get(j + 1).copied().unwrap_or(b' ');
                    j += 2;
                    match e {
                        b'n' => s.push('\n'),
                        b't' => s.push('\t'),
                        b'r' => s.push('\r'),
                        b'0' => s.push('\0'),
                        b'\\' => s.push('\\'),
                        b'"' => s.push('"'),
                        b'\'' => s.push('\''),
                        b'\n' => {
                            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                                j += 1;
                            }
                        }
                        b'u' => {
                            let end = text[j..].find('}').map(|e| j + e);
                            match end.and_then(|e| {
                                u32::from_str_radix(&text[j + 1..e], 16)
                                    .ok()
                                    .map(|v| (e, v))
                            }) {
                                Some((e, v)) => {
                                    match char::from_u32(v) {
                                        Some(ch) => s.push(ch),
                                        None => ok = false,
                                    }
                                    j = e + 1;
                                }
                                None => ok = false,
                            }
                        }
                        b'x' => {
                            match u8::from_str_radix(&text[j..(j + 2).min(text.len())], 16) {
                                Ok(v) if v < 128 => s.push(v as char),
                                _ => ok = false,
                            }
                            j += 2;
                        }
                        _ => ok = false,
                    }
                } else {
                    let ch = text[j..].chars().next().unwrap();
                    s.push(ch);
                    j += ch.len_utf8();
                }
            }
            if ok {
                out.push(s);
            }
            i = j + 1;
            continue;
        }
        i += 1;
    }
    out.retain(|s| {
        s.len() >= 6
            && [
                "fn ", "struct ", "enum ", "trait ", "use ", "impl ", "effect ", "model ",
            ]
            .iter()
            .any(|k| s.contains(k))
    });
    out
}

/// The sources of the parser test suites give the same CST and diagnostics.
#[test]
fn parser_test_corpus_matches_the_rust_parser() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(root().join("crates/vesper-syntax/tests"))
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    files.push(root().join("tests/self_host_parse.rs"));
    files.push(root().join("tests/self_host_front_end.rs"));
    files.sort();
    let mut cases = 0;
    let mut failures = vec![];
    for path in files {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (i, source) in rust_string_literals(&text).into_iter().enumerate() {
            cases += 1;
            if let Some(d) = compare(&source) {
                failures.push(format!("{} literal {i} {source:?}: {d}", path.display()));
            }
        }
    }
    if !under_bazel() {
        assert!(cases >= 200, "{cases} corpus sources");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Hand-written edge cases: every lexer rule's corner, recovery paths and
/// every limit (depth, diagnostics, tokens and source bytes).
#[test]
fn edge_cases_and_limits_match_the_rust_parser() {
    let mut cases: Vec<String> = [
        "effect alias PublicRow = [Leaf, Empty, label: E[u8]]; effect alias Empty = []; effect alias Leaf = [Fail[fn(u8) -> u8 eff [E]]]; fn example[r: eff](f: fn(u8) -> u8 eff [Leaf]) eff [PublicRow | r] {}",
        "pub effect alias Private = [];",
        // Alias errors (`effect_aliases::expand`): name order, arguments,
        // erased array elements and handlers.
        "effect alias A = [F[[fn() eff [A]; 0]]]; effect alias B = []; fn f() eff [B[]] {}",
        "effect alias Z = [Y]; effect alias Y = [Z]; effect alias A = [l: B]; effect alias B = [];",
        "effect alias A = []; fn f(x: fn() eff [A[u8]]) {}",
        "effect alias A = []; pub fn f() eff [l: A] {} fn g(y: u8) -> fn() eff [A[u8]] {}",
        "effect alias A = []; fn f() { handle l: A in {} with {} }",
        "effect alias A = [| r]; effect alias A = [];",
        "fn f() { with model First { with model Second { g() }; } let x = with model Third { h() }; x }",
        "fn projected(x: [Wrap[u8] as Convert[bool]]::Output) -> [X as Convert[u8]]::Output { x }",
        "fn f(x: [[X as Convert[bool]]::Output; 2], y: [N, M * K]) -> [[X as A]::Item as B]::Output { x }",
        "fn forward[r: eff](x: u8) eff [r] { Box[T]::new(x); Buffer[@16]::make[u8](x); f[eff r](x); f[eff [E | r]](x); (x)[r](); }",
        "fn f() { let A { item: B { n, .. }, .. } = source; match source { A { .. } => x } }",
        "fn f() { if let Some(mut x) = option { x = 42; x } else { 0 }; while let A { field: Some(mut x), .. } = value { x = 42; } }",
        "fn f() { if let Some(mut _) = option {} }",
        // Wrapping updates (`+%=`, `-%=`, `*%=`) and their refused places.
        "fn f() { x +%= 1; self.a.b -%= y +% 2; z *%= w *%= 3; x +%= }",
        "fn f() { (x) +%= 1; a[i] -%= 1; g().n *%= 2; x.self +%= 1; 0 +%= 1; +%= 1; }",
        "fn f() { x+%=1; x +% = 1; x + %= 1; x . +%= 1; s.a /* c */ . b +%= 1; }",
        "fn f() { state +%= 1; row.eff -%= 2; with.state *%= 3; handle +%= 1; effect.copy -%= 1; }",
        // Qualified paths, `pub use`, `super` and open intervals (#1106).
        "use super::super::m::{a, B as C, state as linear};",
        "pub use self::m::f; pub use @a/b-c::m::T; pub use super::x; pub use x::y; pub use;",
        "use x::y; use super; use super::; use self::with::linear::f;",
        "fn f(s: S) { s[..]; s[a..]; s[..b]; s.a.b[..]; (s)[1..]; f()[..]; s[..][..]; s[1 + 2..] }",
        "fn f() { s[..; s[a.. }",
        "fn f(state: u8, with: u8) -> u8 { let linear = state + with; linear.with.state }",
        "fn f(k: u8) -> u8 { match k { 1 | 2 | 3 => 0, T::A(x) | T::B(x) => x, (0, _) | (_, 0) => 1, 1 | => 2, | 1 => 3, 1 || 2 => 4, _ => 5 } }",
        "fn f() -> self::m::T[u8] eff [self::E, a: super::F, @a/b::G[u8] | r] { g[self::T](x); g[super::T](x); g[@a/b::T](x) }",
        "fn f() { let x = super::m::P { a: 1 }; match x { self::E::A(y) => y, @a/b::E::B { q } => q, super::C => 0 } }",
        "fn f() { handle self::m::E in { 0 } with { return x => x } }",
        "fn f() { @a /b::c; @a/b; self::; super::1 }",
        "fn f(let: u8, if: u8) { x.match; s.impl }",
        "enum H: _ { A = 6, B, C = H::B << 3 } fn f(x: i32) -> u64 { match H::A { H::B => 1, _ => if x == H::C { H::A } else { 0 } } }",
        "pub enum C: u8 { A, B = 2, D = C::B + 1, } enum E: u64 {} enum G[T]: u8 { A } enum H: u8 { A(u8), B } enum I: u8 { A = } enum J: [u8; 2] { K = [1, 2] }",
        "fn f(c: u8) -> u8 { match c & C::Mask { C::A => 1, self::m::C::B | LIMIT => 2, _ => 3 } }",
        "fn f[r](x: T[self::m::U, r]) {}",
        // Fixed-size arrays and module constants (#1115).
        "const A: u8 = 1; pub const B: [u8; 2] = [1; 2]; const c: u8 = 1; pub const; const A u8 = ;",
        "fn f(a: [[u8; 300]; 300], b: [(u8, u8); 40000], c: [T; ], d: [u8; x], e: [u8; 0x10], g: [u8; 1_0], h: [u8; 99999999999999999999]) {}",
        "fn f(a: [u8, (x; 1)], b: [[u8; 2]], c: [(u8; 2)], d: [u8; 2) {}",
        "fn f() { [0; 70000]; [[1, 2]; 40000]; [f(); 0]; [(1, 2); 3]; [x; y]; [1; 0x10]; [-x; 2]; [a + b * c; 2]; [x = 1; 2] }",
        "fn f() { [{ (1, 2) }; 40000]; [{ 1; }; 70000]; [(1, (2, 3)); 30000]; []; [1, 2, 3,]; [1; 2, 3]; [1, 2; 3]; [; 2] }",
        "fn f() { [[[1; 300]; 300]; 0]; [(); 70000]; [f(); 70000]; [f(); 0]; ((1, 2), [3; 4]) }",
        "",
        " ",
        "fn",
        "\"abc",
        "é#`x",
        "1.e5 1.5e+ 0x 0x_ 1_000.5 1e5 12ee 0b1 1. 00.5e-3x 1E-x 0X1F 9_ _9 1.2e3.4",
        "\"a\\\nb\"",
        "/* /* */",
        "/**/ /*/ */",
        "\"\\é\" \"é",
        "..= .. ... ..=. @@@ ::: -> => == != <= >= << >> && || |= &= += -= *= /= %=",
        "a'b \u{1} \u{b} \\",
        "fn f() { \"\\uD800\" \"\\uDC00\" \"\\uD834\\uDD1E\" \"\\uD834\\u0041\" \"\\/\" \"\\U0041\" \"\\uD834\" }",
        "fn f() { \"a\u{1}\" \"a\u{7f}\tb\" \"\\u00E9\\u00e9\" \"\\u12\" }",
        "fn f() -> u64 { 18446744073709551615 + 18446744073709551616 + 0xffffffffffffffff + 0x10000000000000000 + 0x0000000000000000000000000001 + 0x_ }",
        "tiled(8) struct A { x: u32 } tiled(4294967296) struct B {} tiled(0x8) struct C {} tiled(8_) struct D {} tiled(x) struct E {} tiled(8) fn f() {}",
        "fn f() { region r(0) { 1 } region r(1073741824) { 1 } region r(1073741825) { 1 } region r(x) {} region r { } }",
        "fn f() { match 1 { -true => 0, -thing => 1, -1 => 2, -1.5 => 3, -\"s\" => 4, } }",
        "fn f() { let x = 1 x }",
        "fn f() { match 1 { 1 => 2 3 => 4 } }",
        "fn f() { a::b @@ @ -> => == $ }",
        "fn f() { if a {} b; loop {} c; for x in 0..n {} d; match x {} e; (if a {} else {}) f }",
        "fn break() {} fn f() { break; continue; for(1); loop {} } fn continue() {} fn g(for: i64) { for }",
        "fn f[e: eff](xs: (i64, i64), e: i64) -> i64 { xs[e] } fn g[e: eff](xs: (i64, i64)) -> i64 { xs[e] }",
        "fn f() { TiledSeq::load_tile_vec[@c](x); t.col_get[@c](x); t.col_set[@c](); t.other[c](x) }",
        "fn f() { Box::new[dyn Show](x); f[fn() -> i64](g); f[u8](1); f[Unit](1); x[y]; x[a..b]; x[A](); x[[M]](y) }",
        // Function objects `dyn Fn(..)` (#1084) and their recovery (#1155).
        "fn f(w: dyn FnMut(in u8) -> u8 eff [e], v: dyn Fn(), u: dyn FnOnce(sink S, inout T), t: dyn Fnx(u8), s: dyn Fn[u8], r: dyn FnMut(u8 -> ) {}",
        "trait T[A: Tr, B: Other] {} effect E[T: Ord] {} trait U {}",
        "effect E[T: Ord] { fn op(); } trait U {}",
        "use @scope/name::{a, b as c}; use self::x::y; use self::{}; use a::b; pub use @x/y::z; use @a/b-c::d::{E as F, g}; use model M;",
        "pub fn f() {} pub @fip fn g() {} @fip pub fn h() {} @fip struct S {} pub copy struct T {} pub trait X {} pub model M: T for X {}",
        "impl[T: Ord] Vec[T] { fn f(in self) {} pub fn g() {} @fip fn h() {} } impl Show for X { type A = B; fn f() {} } impl @a/b::C for D {} impl fn() for X {} impl (A, B) for X {}",
        "model M[e: eff]: T[e] for X where X: Y, Z: W { type A = i64; fn f(in self) -> <T as Tr>::A {} }",
        "struct S { pub x: i64, pub: i64, hot y: u8, cold z: u8, pub hot w: u8, v: u8 @@ copy, u: u8 @@ }",
        "enum E { A, B(i64, (u8, u8)), C { x: i64 }, D() } wire struct W { a: u32 } copy enum F {}",
        "fn f(in x: T, inout y: U, sink z: V, w.a.{b, c.d}: W, q) -> fn @copy (in i64) -> i64 eff [e] eff [a: E[x] | r, F, | t] where T: Ord {}",
        "fn f() -> A[e: E[u8] | r, x, u8, 16, dyn T[x], fn() | e, (A, B) | r, [M, N * 4, 128]] {}",
        "fn f() { let mut x: i64 = 1; let mut: i64 = 2; let (a, B { c, d: _ }, C(e)) = y; |x: i64, y| x + y; || 1; |x| @copy -> i64 eff [] x; }",
        "fn f() { handle E state s = 0 in { op() } with { return x => x, op(a, k) => k(a), } handle l: E[i64] in {} with { return _ => 0 } }",
        "fn f() { -1; - -1; -x; !x; ~x; a = b = c; a += 1; a.b.c?.d(); S { x, y: 1 }; if S {} {} ; (1,); (); (1, 2) }",
        "fn f() { 1 + 2 * 3 - 4 / 5 % 6 << 7 >> 8 & 9 ^ 10 | 11 == 12 != 13 < 14 <= 15 > 16 >= 17 && 18 || 19 }",
        "fn f() { let x = ; let y = ; } fn g() { let c = ; }",
        "fn f(x i64) { let y = ; } fn good() {}",
        "fn f() { ` } fn g() { ` }",
        "fn é() {} fn g() { ` }",
        "fn f() { \"open }",
        "fn f() {} /* open",
        "trait T { huh fn f(in self); type A mod copy; type B: mod; }",
        "fn f[e]() {} fn g() -> A[fn() | e] {} fn h[T: mod copy + Ord + Hash, U: mod, N: dim]() {}",
        "} ) ] fn f() { ) } let x = 1; 42",
        "fn f() { x[ } fn g() { f( } fn h() { S { a: } }",
        "fn f() -> <T as Tr[x]>::A {} fn g() -> T::A {} fn h() -> <T Tr>::A {}",
        "fn f() { for x in xs {} for (a, b) in 0..=n {} for 1 in x {} for S { a } in x {} }",
        "fn f() { use model M; let x = { use model N; 1 }; }",
        "struct",
        "fn f(",
        "fn f() { match",
        "impl",
        "use",
        "use @",
        "/// doc\nfn f() {} // trailing",
        // Contextual `effect`, `handle`, `sink` and `inout` (#1244).
        "fn effect() {} fn handle(x: u64) -> u64 { x } struct S { sink: u64, inout: u8, effect: u8, handle: u8 }",
        "fn f(sink: u64, inout: u64, sink s: S, inout inout: u64, sink sink: S) { g(sink, inout); g(sink x, inout y); g(sink.a, sink(1), sink[0], sink - 1, sink as u64); }",
        "fn f() { let effect = 1; let handle = effect; handle = 2; let s = S { sink, handle: 1 }; s.handle(); for sink in 0..2 {} match x { effect => effect } }",
        "fn f() { handle E in { 0 } with { return x => x } handle l: E in {} with {} handle(1); handle; handle self::m::E in {} with {} }",
        "fn f() { g(sink S { a }, inout self.x, sink 1, sink \"s\", sink match x { _ => 1 }, sink if a { b } else { c }, inout !x, sink { 1 }) }",
        "use m::{effect, handle as h, sink}; fn f() { m::effect(); E::handle(); }",
        // 128-bit scalars are type arguments, not rows.
        "fn f(x: Option[u128]) -> Seq[i128] { g[u128, i128](x) }",
        // `handle` before a capitalized name in an import list starts no name.
        "use m::{A, handle\n    B, C}; use m::{x as handle Y};",
        // Literals past u64::MAX (#1244).
        "fn f() { 18446744073709551616; 340282366920938463463374607431768211455; 340282366920938463463374607431768211456; 0xffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff; 0x1_0000_0000_0000_0000_0000_0000_0000_0000 }",
        "fn f() { -170141183460469231731687303715884105728; - -170141183460469231731687303715884105728; -340282366920938463463374607431768211455 }",
        "fn f(x: i128) { match x { -170141183460469231731687303715884105728 => 1, -170141183460469231731687303715884105729 => 2, 340282366920938463463374607431768211455 => 3, -340282366920938463463374607431768211456 => 4, _ => 0 } }",
        "fn f() { region r(18446744073709551616) { 1 } }",
        // SH5 lane 4 (#1327): `if`/`match` operands, `handle` statements,
        // `copy`/`affine` names, reserved keywords.
        "fn f(a: bool, b: bool) -> bool { a && if b { true } else { false } } fn g(a: bool) -> bool { a || match x { 0 => true, _ => false } }",
        "fn f() { 1 + if a { 2 } else { 3 } * 4; x == match y { _ => 1 }.len(); if a && if b { c } else { d } { 1 } else { 2 }; !if a { b } else { c }; if a { } -1 }",
        "fn f() { handle E in { 0 } with { return x => x } let y = 1; region r { 1 } y }",
        "fn copy(copy: u64) -> u64 { copy } fn affine() {} struct S { copy: u64, affine: u8 } fn f() { let copy = copy(1); let s = S { copy, affine: 2 }; s.copy(); copy[0]; match copy { copy => copy } g(sink copy, inout affine, sink with); for copy in 0..2 {} }",
        "copy struct P { x: u64 } pub affine enum E { A } struct H { p: P @@ copy } fn id[T: mod copy + Ord](x: fn @copy (u64) -> u64) {} fn c() { |x| @affine x; }",
        "copy struct Callbacks { pub hot copy get: copy fn() -> u64, copy: u64 } fn check[T: copy + Ord](x: T) -> T { x } fn call() { f[linear fn()](x); }",
        "struct F { copy x: u64 @@ copy } fn g[T: copy + mod linear](x: T, h: copy fn @affine()) {}",
        "fn f() { let in = 1; let fn = 2; let (a, mod) = (1, 2); } fn g(match: u64, struct: u8) {} fn h() { let x = s.impl; }",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    // Depth: nested parentheses, blocks, types, patterns, unary chains,
    // postfix and binary chains around the 128 limit.
    for n in [60, 63, 64, 65, 126, 127, 128, 129, 130, 200] {
        cases.push(format!("fn f() {{ {}1{} }}", "(".repeat(n), ")".repeat(n)));
        cases.push(format!("fn f() {}{}", "{".repeat(n), "}".repeat(n)));
        cases.push(format!(
            "fn f() -> {}i64{} {{}}",
            "(".repeat(n),
            ")".repeat(n)
        ));
        cases.push(format!(
            "fn f() {{ let {}x{} = 1; }}",
            "(".repeat(n),
            ")".repeat(n)
        ));
        cases.push(format!("fn f() {{ {}x }}", "-".repeat(n)));
        cases.push(format!("fn f() {{ {}1 }}", "-".repeat(n)));
        cases.push(format!("fn f() {{ x{} }}", ".y".repeat(n)));
        cases.push(format!("fn f() {{ x{} }}", "?".repeat(n)));
        cases.push(format!("fn f() {{ x{} }}", " + y".repeat(n)));
        cases.push(format!("fn f() {{ x{} }}", " = y".repeat(n)));
        cases.push(format!("fn f() {{ {}x }}", "|a| ".repeat(n)));
        cases.push(format!(
            "fn f() {{ {}1{} }}",
            "if a { ".repeat(n),
            " }".repeat(n)
        ));
        cases.push(format!("fn f(a.{}b) {{}}", "a.".repeat(n)));
        cases.push(format!(
            "fn f() -> A{}{} {{}}",
            "[A".repeat(n),
            "]".repeat(n)
        ));
    }
    // The or-pattern expansion budget (`OR_PATTERN_EXPANSION`): copying a
    // body too often is E0002 at the end of the arm (#1155).
    for alts in [2, 300, 500, 900] {
        let pats = vec!["1"; alts].join(" | ");
        let body = format!("{{ {} 0 }}", "x; ".repeat(300));
        cases.push(format!(
            "fn f(x: u8) -> u8 {{ match x {{ {pats} => {body}, _ => match x {{ 2 | 3 => {body} }} }} }}"
        ));
    }
    // Heights: a parenthesized chain resets the depth but not the AST
    // height, so these reach the height limit (`record_expr`) first. The
    // atoms cover literal folding (`-1` is one literal, `-x` a unary).
    for n in [60, 62, 63, 64, 65, 66, 70] {
        for atom in [
            "x", "-1", "- -1", "-x", "x.y", "f(x)", "x?", "{ x }", "-1.5",
        ] {
            let inner = vec![atom; n].join(" + ");
            let outer = format!(" + {atom}").repeat(n);
            cases.push(format!("fn f() {{ ({inner}){outer} }}"));
            cases.push(format!("fn f() {{ ({inner}).y{} }}", ".y".repeat(n)));
            cases.push(format!("fn f() {{ (({inner}) + {atom}){outer} }}"));
            cases.push(format!("fn f() {{ {{ ({inner}) }}{outer}; }}"));
            cases.push(format!(
                "fn f() {{ match ({inner}) {{ _ => ({inner}){outer} }} }}"
            ));
        }
    }
    // Diagnostics: past 128 lexical and parse errors.
    for n in [100, 127, 128, 129, 200] {
        cases.push("`".repeat(n));
        cases.push(format!("fn f() {{ {} }}", "let = ;".repeat(n)));
        cases.push(format!("{}fn f() {{}}", "` ".repeat(n)));
        cases.push(format!("{} `", ")".repeat(n)));
    }
    // Tokens: past the old 65,536-token default and around the 262,144-token
    // limit (`lexer::HARD_TOKENS`, the default since #2880).
    for n in [32767, 32768, 32769, 40000, 131071, 131072, 131073] {
        cases.push("a ".repeat(n));
        cases.push(format!("fn f() {{ {} }}", "x;".repeat(n)));
    }
    // Source bytes: around the 1 MiB budget, with a split UTF-8 character.
    let mib = 1 << 20;
    cases.push("a".repeat(mib));
    cases.push("a".repeat(mib + 1));
    cases.push(format!("{}é", "a".repeat(mib - 1)));
    cases.push(format!("{}éé", "a".repeat(mib - 2)));
    let mut failures = vec![];
    for (i, source) in cases.iter().enumerate() {
        if let Some(d) = compare(source) {
            let shown: String = source.chars().take(120).collect();
            failures.push(format!("case {i} {shown:?}: {d}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A deterministic generator (SplitMix64).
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

/// Fragments the fuzzer inserts: every token kind, every keyword and
/// contextual word, broken literals and comments, and non-ASCII text.
const FRAGMENTS: &[&str] = &[
    "fn",
    "let",
    "struct",
    "enum",
    "effect",
    "impl",
    "copy",
    "affine",
    "linear",
    "mod",
    "eff",
    "in",
    "inout",
    "sink",
    "self",
    "handle",
    "state",
    "with",
    "return",
    "match",
    "if",
    "else",
    "true",
    "false",
    "use",
    "model",
    "pub",
    "@fip",
    "trait",
    "tiled(8)",
    "wire",
    "for",
    "where",
    "as",
    "type",
    "dim",
    "dyn",
    "hot",
    "cold",
    "mut",
    "region",
    "loop",
    "break",
    "continue",
    "_",
    "TiledSeq",
    "load_tile_vec",
    "u8",
    "i64",
    "bool",
    "Unit",
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    ",",
    ";",
    ":",
    "::",
    ".",
    "..",
    "..=",
    "?",
    "@",
    "@@",
    "->",
    "=>",
    "=",
    "+=",
    "-=",
    "*=",
    "/=",
    "%=",
    "|=",
    "&=",
    "+",
    "-",
    "*",
    "/",
    "%",
    "==",
    "!=",
    "<",
    "<=",
    ">",
    ">=",
    "<<",
    ">>",
    "&&",
    "||",
    "!",
    "|",
    "&",
    "^",
    "~",
    "$",
    "x",
    "Y",
    "0",
    "1.5",
    "2e3",
    "0x1f",
    "0x_",
    "18446744073709551616",
    "\"s\"",
    "\"\\q\"",
    "\"\\uD800\"",
    "\"",
    "\\",
    "/*",
    "*/",
    "//",
    "é",
    "`",
    "#",
    "'",
    "\n",
    " ",
    "\t",
];

fn mutate(rng: &mut Rng, source: &str) -> String {
    let mut s: Vec<char> = source.chars().collect();
    let edits = 1 + rng.below(6);
    for _ in 0..edits {
        let at = rng.below(s.len() + 1);
        match rng.below(5) {
            0 if !s.is_empty() => {
                let len = 1 + rng.below(12);
                let end = (at + len).min(s.len());
                s.drain(at.min(s.len())..end);
            }
            1 if !s.is_empty() => {
                let from = rng.below(s.len());
                let len = (1 + rng.below(40)).min(s.len() - from);
                let piece: Vec<char> = s[from..from + len].to_vec();
                s.splice(at..at, piece);
            }
            2 => s.truncate(at),
            _ => {
                let f = FRAGMENTS[rng.below(FRAGMENTS.len())];
                s.splice(at..at, f.chars());
            }
        }
    }
    s.into_iter().collect()
}

fn soup(rng: &mut Rng) -> String {
    let n = 1 + rng.below(80);
    let mut s = String::new();
    for _ in 0..n {
        s.push_str(FRAGMENTS[rng.below(FRAGMENTS.len())]);
        if rng.below(3) != 0 {
            s.push(' ');
        }
    }
    s
}

/// Edited repository sources and token soup from a fixed seed.
#[test]
fn fuzzed_corpus_matches_the_rust_parser() {
    let mut files = repository_sources();
    files.retain(|p| std::fs::metadata(p).is_ok_and(|m| m.len() < 64 * 1024));
    let sources: Vec<String> = files
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect();
    assert!(!sources.is_empty());
    let rounds: usize = std::env::var("VESPER_FRONT_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let mut rng = Rng(0x5348_3037_6672_6f6e);
    let mut failures = vec![];
    for round in 0..rounds {
        let source = if round % 4 == 3 {
            soup(&mut rng)
        } else {
            let base = &sources[rng.below(sources.len())];
            mutate(&mut rng, base)
        };
        if let Some(d) = compare(&source) {
            let shown: String = source.chars().take(200).collect();
            failures.push(format!("round {round} {shown:?}: {d}"));
            if failures.len() >= 10 {
                break;
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The front end frees every sequence it allocates.
#[test]
fn parsing_frees_its_tables() {
    let f = front();
    let source = std::fs::read_to_string(root().join(PACKAGE).join("src/parse.ves")).unwrap();
    // Warm up, then compare the live count around a second parse.
    let _ = call(&f.counts, &source);
    let before = vesper::seq::native_runtime::live_allocations();
    let counts = call(&f.counts, &source);
    let after = vesper::seq::native_runtime::live_allocations();
    assert!(counts >> 32 > 1000, "{counts:#x}");
    assert_eq!(before, after, "live sequences before and after a parse");
    let tokens = call(&f.lex, &source);
    assert_eq!(tokens, counts >> 32);
    assert_eq!(vesper::seq::native_runtime::live_allocations(), after);
}

// ---------------------------------------------------------------- backends

fn mix(acc: u64, v: u64) -> u64 {
    acc.wrapping_mul(1099511628211).wrapping_add(v)
}

/// The fold `DIGEST_DRIVER` computes over the result rows of one parse.
fn rows_digest(t: &Tables) -> u64 {
    let mut words = vec![
        t.tokens.len() as u64,
        t.nodes.len() as u64,
        t.diagnostics.len() as u64,
    ];
    for r in t.tokens.iter().chain(&t.nodes) {
        words.extend_from_slice(r);
    }
    for (code, start, end, message) in &t.diagnostics {
        words.extend_from_slice(&[*code, *start, *end, message.len() as u64]);
        words.extend(message.bytes().map(u64::from));
    }
    words.into_iter().fold(7, mix)
}

/// A driver package that folds the result rows of `parse_tables` over the
/// sources into one digest (`main`), depending on the front end by path.
fn digest_driver(sources: &[&str]) -> (Temp, u64) {
    let temp = Temp::new();
    let front = std::fs::canonicalize(root().join(PACKAGE)).unwrap();
    let manifest = format!(
        "[package]\nname = \"@local/front-driver\"\nversion = \"0.1.0\"\nedition = \"2026\"\ncapability_ceiling = [\"Fail\"]\n\n[dependencies]\n\"@vesper/front\" = {{ version = \"^0.1\", path = \"{}\" }}\n",
        front.display().to_string().replace('\\', "/")
    );
    let mut main = String::from(
        "use @vesper/front::{parse_tables};\n\nfn mix(acc: u64, v: u64) -> u64 {\n    wrapping_add(wrapping_mul(acc, 1099511628211), v)\n}\n\nfn digest(in s: Str) -> u64 {\n    let rows = parse_tables(in s);\n    let mut acc: u64 = 7;\n    for i in 0..rows.len() {\n        acc = match rows.try_get(i) {\n            Option::Some(v) => mix(acc, v),\n            Option::None => acc,\n        };\n    }\n    acc\n}\n\nfn main() -> u64 {\n    let mut acc: u64 = 1;\n",
    );
    let mut expected = 1u64;
    for s in sources {
        main.push_str(&format!(
            "    acc = mix(acc, digest(in {}));\n",
            serde_json::to_string(s).unwrap()
        ));
        expected = mix(expected, rows_digest(&rust_tables(s)));
    }
    main.push_str("    acc\n}\n");
    std::fs::write(temp.0.join("Loom.toml"), manifest).unwrap();
    std::fs::create_dir_all(temp.0.join("src")).unwrap();
    std::fs::write(temp.0.join("src/main.ves"), main).unwrap();
    (temp, expected)
}

static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-front-v2-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn load_driver(dir: &Path) -> check::Checked {
    let assembled = packages::load(dir).unwrap();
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
    checked
}

/// Small sources that reach every parser path the evaluator can afford.
const SMALL: &[&str] = &[
    "",
    "fn f() -> u64 { 0x_ + 18446744073709551616 } /* open",
    "use @a/b::{c as d}; pub fn f[T: Ord, e: eff](in x: T) -> T eff [e] where T: Ord { let y = x; y }",
    "struct S { pub x: i64, hot y: u8 } enum E { A, B(i64), C { x: u8 } } impl S { fn f(in self) {} }",
    "trait T[A: Tr] { type X: mod copy; fn f(in self); } model M: T for X { type X = i64; fn f(in self) {} }",
    "fn f() { match x { -1 => 0, S { a, b: _ } => 1, (c, D(e)) => 2 } handle E state s = 0 in { op() } with { return v => v, op(k) => k(1) } }",
    "fn f() { for i in 0..n { if a { continue; } else { break; } } loop {} region r(16) { x[a..b]; f[u8](1); |y| y + 1 } }",
    "fn f() { \"\\uD800\" ` é let = ; }",
];

/// The JIT without optimization, the evaluator and an executable agree
/// with the Rust parser (the optimized JIT is the rest of this file).
#[test]
fn backends_agree_on_small_sources() {
    let (dir, expected) = digest_driver(SMALL);
    let c = load_driver(&dir.0);
    for optimize in [false, true] {
        let got = native::jit_with_options(&c.world, "main", optimize)
            .unwrap_or_else(|e| panic!("JIT (optimize {optimize}): {e}"))
            .to_string();
        assert_eq!(got, expected.to_string(), "JIT (optimize {optimize})");
    }
    let mut runtime = vesper::runtime::Runtime::new(&c.world);
    runtime.optimize = false;
    runtime.fuel = 4_000_000_000;
    let got = runtime.run("main", vec![]).unwrap().to_string();
    assert_eq!(got, expected.to_string(), "evaluator");
    let links = cfg!(unix)
        && std::process::Command::new("cc")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
    if links {
        let exe = dir.0.join("driver");
        let built = std::process::Command::new(env!("CARGO_BIN_EXE_vesper"))
            .arg("build")
            .arg(&dir.0)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "vesper build failed\n{}{}",
            String::from_utf8_lossy(&built.stdout),
            String::from_utf8_lossy(&built.stderr)
        );
        let status = std::process::Command::new(&exe).output().unwrap().status;
        assert_eq!(status.code(), Some((expected & 0xff) as i32), "executable");
    }
}

// ---------------------------------------------------------------- editor mode

/// One `parse_recovery`, as rows: the error code (`recover.ves`), or the
/// CST and diagnostic rows, each declaration's 12 words and each site's
/// words (`parse_editor_tables` in lib.ves).
#[derive(Debug, PartialEq, Eq)]
enum Editor {
    Failed(u64),
    Parsed {
        tables: Tables,
        declarations: Vec<[u64; 12]>,
        sites: Vec<Vec<u64>>,
    },
}

fn error_code(e: recovery::Error) -> u64 {
    use recovery::{Error as E, Resource as R};
    match e {
        E::InvalidLimits => 1,
        E::InvalidSpan => 2,
        E::CstMismatch => 3,
        E::InvalidInventory => 4,
        E::Allocation => 5,
        E::Unsupported => 6,
        E::Budget(r) => {
            10 + match r {
                R::Source => 0,
                R::Tokens => 1,
                R::Diagnostics => 2,
                R::Depth => 3,
                R::Sites => 4,
                R::Declarations => 5,
                R::Metadata => 6,
                R::Work => 7,
                R::Identifier => 8,
            }
        }
    }
}

fn span_words(span: Option<&std::ops::Range<usize>>) -> [u64; 2] {
    span.map_or([u64::MAX; 2], |s| [s.start as u64, s.end as u64])
}

/// `vesper_syntax::parser::parse_recovery` as rows.
fn rust_editor(source: &str, limits: recovery::Limits) -> Editor {
    let syntax = match parser::parse_recovery(source, limits) {
        Ok(s) => s,
        Err(e) => return Editor::Failed(error_code(e)),
    };
    let tables = tree_rows(&syntax.syntax(), syntax.diagnostics());
    let declarations = syntax
        .declarations()
        .iter()
        .map(|d| {
            let [ns, ne] = span_words(d.name_span.as_ref());
            let [bs, be] = span_words(d.body_span.as_ref());
            let [gs, ge] = span_words(d.body_green_span.as_ref());
            [
                d.kind as u64,
                ns,
                ne,
                d.span.start as u64,
                d.span.end as u64,
                d.header_span.start as u64,
                d.header_span.end as u64,
                bs,
                be,
                gs,
                ge,
                d.status as u64,
            ]
        })
        .collect();
    let sites = syntax
        .sites()
        .iter()
        .map(|s| {
            let mut row = vec![
                s.span.start as u64,
                s.span.end as u64,
                s.kind as u64,
                s.owner.map_or(u64::MAX, |o| o as u64),
            ];
            match &s.receiver {
                None => row.push(u64::MAX),
                Some(r) => {
                    row.push(r.projections.len() as u64);
                    row.extend(span_words(Some(&r.root)));
                    for p in &r.projections {
                        row.extend(span_words(Some(p)));
                    }
                }
            }
            row
        })
        .collect();
    Editor::Parsed {
        tables,
        declarations,
        sites,
    }
}

/// The packed limit words of `parse_editor_tables` (`editor_limits`).
fn pack_limits(l: recovery::Limits) -> (u64, u64) {
    let d = recovery::Limits::default();
    assert_eq!(l.parse.max_source_bytes, d.parse.max_source_bytes);
    assert_eq!(l.max_metadata_bytes, d.max_metadata_bytes);
    let a = l.parse.max_diagnostics as u64
        | (l.parse.max_depth as u64) << 8
        | (l.max_sites as u64) << 16
        | (l.max_declarations as u64) << 32
        | (l.max_identifier_bytes as u64) << 48;
    let b = l.max_work as u64 | (l.parse.max_tokens as u64) << 32;
    (a, b)
}

fn vesper_editor(source: &str, limits: recovery::Limits) -> Editor {
    let (a, b) = pack_limits(limits);
    let words = call_words(&front().editor, source, &[a, b]);
    if words[0] != 0 {
        assert_eq!(words.len(), 1, "a failed parse has one word");
        return Editor::Failed(words[0]);
    }
    let (decls, sites) = (words[1] as usize, words[2] as usize);
    let mut at = 3;
    let tables = tables_at(&words, &mut at);
    let mut declarations = vec![];
    for _ in 0..decls {
        let mut d = [0; 12];
        d.copy_from_slice(&words[at..at + 12]);
        at += 12;
        declarations.push(d);
    }
    let mut out = vec![];
    for _ in 0..sites {
        let mut row = words[at..at + 5].to_vec();
        at += 5;
        if row[4] != u64::MAX {
            let n = 2 + 2 * row[4] as usize;
            row.extend_from_slice(&words[at..at + n]);
            at += n;
        }
        out.push(row);
    }
    assert_eq!(at, words.len(), "trailing editor words");
    Editor::Parsed {
        tables,
        declarations,
        sites: out,
    }
}

/// Compares one editor parse; returns the difference, if any.
fn compare_editor(source: &str, limits: recovery::Limits) -> Option<String> {
    let rust = rust_editor(source, limits);
    let vesper = vesper_editor(source, limits);
    if rust == vesper {
        return None;
    }
    Some(match (&rust, &vesper) {
        (
            Editor::Parsed {
                tables: rt,
                declarations: rd,
                sites: rs,
            },
            Editor::Parsed {
                tables: vt,
                declarations: vd,
                sites: vs,
            },
        ) => {
            if rt != vt {
                first_difference(source, rt, vt)
            } else if rd != vd {
                let i = rd.iter().zip(vd).position(|(r, v)| r != v);
                format!(
                    "declaration {i:?}: rust {:?}, vesper {:?}",
                    i.and_then(|i| rd.get(i)).or(rd.get(vd.len())),
                    i.and_then(|i| vd.get(i)).or(vd.get(rd.len()))
                )
            } else {
                let i = rs.iter().zip(vs).position(|(r, v)| r != v);
                format!(
                    "site {i:?}: rust {:?}, vesper {:?}",
                    i.and_then(|i| rs.get(i)).or(rs.get(vs.len())),
                    i.and_then(|i| vs.get(i)).or(vs.get(rs.len()))
                )
            }
        }
        _ => format!("rust {}, vesper {}", summary(&rust), summary(&vesper)),
    })
}

fn summary(e: &Editor) -> String {
    match e {
        Editor::Failed(code) => format!("error {code}"),
        Editor::Parsed {
            declarations,
            sites,
            ..
        } => format!("{} declarations, {} sites", declarations.len(), sites.len()),
    }
}

/// Repository sources whole and cut short give the same editor syntax.
#[test]
fn editor_mode_matches_parse_recovery_on_the_repository() {
    let files = repository_sources();
    let limits = recovery::Limits::default();
    let mut failures = vec![];
    let mut parsed = 0;
    for (n, path) in files.iter().enumerate() {
        let Ok(source) = std::fs::read_to_string(path) else {
            continue;
        };
        let mut cases = vec![source.clone()];
        if n % 3 == 0 {
            // Cuts at a third, half and nine tenths of the file.
            for cut in [source.len() / 3, source.len() / 2, source.len() * 9 / 10] {
                let mut at = cut;
                while !source.is_char_boundary(at) {
                    at -= 1;
                }
                cases.push(source[..at].to_owned());
            }
        }
        for (i, case) in cases.iter().enumerate() {
            if let Editor::Parsed { .. } = rust_editor(case, limits) {
                parsed += 1;
            }
            if let Some(d) = compare_editor(case, limits) {
                failures.push(format!("{} case {i}: {d}", path.display()));
            }
        }
        if failures.len() >= 10 {
            break;
        }
    }
    if !under_bazel() {
        assert!(parsed >= 800, "{parsed} parsed sources");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Recovery paths: every editor branch of the parser and the driver.
#[test]
fn editor_mode_matches_parse_recovery_on_edge_cases() {
    let mut cases: Vec<String> = [
        "",
        "   // only trivia\n",
        "effect alias Local = [Fail[u64]]; fn f() eff [Local] {}",
        "effect alias Broken = [Fail[u64]; fn f() {}",
        "fn f() { x. }",
        "fn f() { a.b.c. }",
        "fn f() { (a).b. ; self.x. ; state.y. }",
        "fn f() { a.b().c. ; a[0]. ; A::b. ; x.. }",
        "fn f() { a. . }",
        "fn f() -> u64 { let x = 1 let y = 2; y }",
        "fn f() { g() h() }",
        "fn f() { g(; let x = 1; }",
        "fn f() { let x = ; x }",
        "fn f() { if a { } else { } x y z; }",
        "fn f() { [1, 2; }",
        "fn f() { ) }",
        "fn f() { x + }",
        "fn f() { (x, ) ] }",
        "fn f(x: u64 { x }",
        "fn f() -> { 1 }",
        "fn f[T](x: T) -> T { x }",
        "pub fn f() {} @fip fn g() {} @fip pub fn h() {} pub @fip fn i() {}",
        "copy fn f() {}",
        "struct S { a: u64 } enum E { A, B(u64) } effect F { fn op() -> u64; }",
        "struct S { a: u64",
        "trait T { fn f(); } model M for T {}",
        "impl S { fn f(self) {} } impl @T for S {}",
        "use @a/b::c; use model M; pub use self::x;",
        "tiled(8) struct S { a: u64 } tiled(x struct T {}",
        "pub copy struct S {} pub linear enum E {}",
        "fn f() { m!(1, 2) } fn g() {}",
        "fn f() { quote { x } } fn g() { syntax_quote { y } }",
        "fn f() { m!( } fn g() {}",
        "x y z fn f() {}",
        "fn f() {} $ fn g() {}",
        "fn f() {} \"unterminated",
        "fn f() { /* unterminated",
        "fn f() { let x = 1; } }",
        "fn f() { { { } }",
        "fn f() { x.{ } }",
        "fn () {}",
        "struct {}",
        "impl",
        "fn f() { use model M; }",
        "fn f() { match x { A => 1, } let y = 2 }",
        "fn f() { handle E { } return 1 2 }",
        "fn f() -> u64 { 1 }\r\n// c\r\nfn g() { x. }\r\n",
        "fn break() { break } fn f() { break. }",
        "fn f(in a: S) { a.b.with. }",
        "fn f() { let a = b. let c = d; }",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    // Deep nesting inside a recovered statement and a body.
    cases.push(format!("fn f() {{ x y {} }}", "(".repeat(60)));
    cases.push(format!(
        "fn f() {{ {}1{} }}",
        "(".repeat(50),
        ")".repeat(50)
    ));
    cases.push(format!("fn f() {{ m!{} }}", "(".repeat(60)));
    // Many declarations and sites.
    cases.push("fn f() {}\n".repeat(300));
    cases.push("fn f() { x. }\n".repeat(300));
    cases.push("fn f() { x. y. z. }\n".repeat(30));
    // A long identifier and a large function (the work budget).
    cases.push(format!("fn {}() {{}}", "a".repeat(300)));
    cases.push(format!("fn f() {{ {} }}", "x + ".repeat(1200) + "x"));
    cases.push(format!("fn f() {{ {} }}", "x + ".repeat(2100) + "x"));
    // Corpus literals of the parser test suites.
    for name in [
        "recovery_parser.rs",
        "incremental.rs",
        "source_macro_syntax.rs",
    ] {
        if let Ok(text) =
            std::fs::read_to_string(root().join("crates/vesper-syntax/tests").join(name))
        {
            cases.extend(rust_string_literals(&text));
        }
    }
    let limits = recovery::Limits::default();
    let mut failures = vec![];
    for (i, source) in cases.iter().enumerate() {
        if let Some(d) = compare_editor(source, limits) {
            let shown: String = source.chars().take(120).collect();
            failures.push(format!("case {i} {shown:?}: {d}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Edited repository sources and token soup, in editor mode.
#[test]
fn editor_mode_matches_parse_recovery_on_the_fuzzed_corpus() {
    let mut files = repository_sources();
    files.retain(|p| std::fs::metadata(p).is_ok_and(|m| m.len() < 64 * 1024));
    let sources: Vec<String> = files
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect();
    let rounds: usize = std::env::var("VESPER_FRONT_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let limits = recovery::Limits::default();
    let mut rng = Rng(0x4544_4954_4f52_0a0a);
    let mut failures = vec![];
    for round in 0..rounds {
        let source = if round % 4 == 3 {
            soup(&mut rng)
        } else {
            let base = &sources[rng.below(sources.len())];
            mutate(&mut rng, base)
        };
        if let Some(d) = compare_editor(&source, limits) {
            let shown: String = source.chars().take(200).collect();
            failures.push(format!("round {round} {shown:?}: {d}"));
            if failures.len() >= 10 {
                break;
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every quota of `recovery::Limits` (but the metadata budget) fails or
/// passes as in Rust.
#[test]
fn editor_limits_match_parse_recovery() {
    let d = recovery::Limits::default();
    let with = |f: &dyn Fn(&mut recovery::Limits)| {
        let mut l = d;
        f(&mut l);
        l
    };
    let sets = [
        with(&|l| l.parse.max_diagnostics = 1),
        with(&|l| l.parse.max_diagnostics = 3),
        with(&|l| l.parse.max_depth = 6),
        with(&|l| l.parse.max_depth = 20),
        with(&|l| l.parse.max_tokens = 300),
        with(&|l| l.max_sites = 2),
        with(&|l| l.max_declarations = 4),
        with(&|l| l.max_identifier_bytes = 4),
        with(&|l| l.max_work = 4000),
        with(&|l| l.max_work = 60_000),
        with(&|l| {
            l.parse.max_diagnostics = 128;
            l.parse.max_depth = 128;
            l.max_sites = 4096;
            l.max_declarations = 4096;
        }),
        with(&|l| l.parse.max_depth = 200),
    ];
    let files = repository_sources();
    let mut sources: Vec<String> = files
        .iter()
        .step_by(23)
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect();
    sources.extend(
        [
            "fn f() { x. y. }",
            "fn f() { a b c d } fn g() { e f }",
            "fn f() { ((((((((x)))))))) }",
            "fn f() { x y ((((((((( }",
            "fn f() {} fn g() {} fn h() {} fn i() {} fn j() {}",
            "fn abcdef() {}",
        ]
        .map(String::from),
    );
    let mut failures = vec![];
    for (i, limits) in sets.iter().enumerate() {
        for source in &sources {
            if let Some(diff) = compare_editor(source, *limits) {
                let shown: String = source.chars().take(80).collect();
                failures.push(format!("limits {i} {shown:?}: {diff}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Editor parses free every sequence they allocate.
#[test]
fn editor_parsing_frees_its_tables() {
    let source = std::fs::read_to_string(root().join(PACKAGE).join("src/recover.ves")).unwrap();
    let broken = source.replace("();", "(;").replace(".len()", ".");
    let limits = recovery::Limits::default();
    for s in [&source, &broken] {
        let _ = vesper_editor(s, limits);
        let before = vesper::seq::native_runtime::live_allocations();
        let _ = vesper_editor(s, limits);
        let after = vesper::seq::native_runtime::live_allocations();
        assert_eq!(
            before, after,
            "live sequences before and after an editor parse"
        );
    }
}

// ------------------------------------------------------- surface profile

/// The limits `sugar_expand` parses with (`sugar_expand::parse`).
fn sugar_limits() -> parser::ParseLimits {
    parser::ParseLimits {
        max_source_bytes: vesper_syntax::lexer::HARD_SOURCE_BYTES,
        max_tokens: vesper_syntax::lexer::HARD_TOKENS,
        ..Default::default()
    }
}

/// `parser::parse_surface_cst` as rows; an `Err(LexLimit)` as in
/// [`rust_tables_with_limits`].
fn rust_surface(source: &str, limits: parser::ParseLimits, include_tests: bool) -> Tables {
    match parser::parse_surface_cst(source, limits, include_tests) {
        Ok(parse) => parse_rows(&parse),
        Err(limit) => Tables {
            diagnostics: vec![(3, 0, 0, limit.to_string())],
            ..Tables::default()
        },
    }
}

fn vesper_surface(source: &str, limits: parser::ParseLimits, include_tests: bool) -> Tables {
    let bytes = limits.max_source_bytes as u64 | u64::from(include_tests) << 32;
    let counts = limits.max_tokens as u64 | (limits.max_diagnostics as u64) << 32;
    tables_from_words(&call_words(&front().surface, source, &[bytes, counts]))
}

fn compare_surface(
    source: &str,
    limits: parser::ParseLimits,
    include_tests: bool,
) -> Option<String> {
    let rust = rust_surface(source, limits, include_tests);
    let vesper = vesper_surface(source, limits, include_tests);
    (rust != vesper).then(|| first_difference(source, &rust, &vesper))
}

#[test]
fn usage_mode_migration_matches_rust() {
    let fixtures = [
        "",
        "fn id[T: mod copy + Ord](value: T) -> T { value }",
        "use self::mod::{value};\nfn mod[T: mod copy](mod: T) -> T { mod }",
        "trait Ops { type Out: mod affine; }",
        "copy struct S { callback: fn @copy(u64) -> u64 @@copy }",
        "copy struct S { copy callback: copy fn(u64) -> u64 }",
        "copy struct S { callback: fn @copy(fn @affine()) -> fn @linear() @@copy }",
        "affine struct S { callback: fn /* type */ @ /* mode */ affine() @@ /* field */ affine }",
        "@cli\nstruct Args { value: i64 is -3..=8 @@copy }",
        "@cli\r\nstruct Args { value: i64 is /* min */ -3 ..= -1\t@@\tcopy }\r\n",
        "@cli\nstruct Args { value: i64 is 0..= @@copy }",
        "@cli struct C[T] { value: T @@copy }",
        "@cli struct C { affine value: i64 @@copy }",
        "test { fn id[T: mod copy](value: T) -> T { value } }",
        "sugar keep: stmt { rule (keep) => { let cb: fn @copy() = || (); } }\nfn id[T: mod copy](value: T) -> T { value }",
        "fn label() -> Str { r#\"fn @copy @@copy mod copy\"# }",
        "\u{feff}\n// café\nfn id[T: mod\tcopy](value: T) -> T { value }\n",
        "affine struct Bad { field: fn @copy( }",
    ];
    let compare = |source: &str| {
        let reference = parser::migrate_usage_modes(source);
        let (status, expected) = match reference {
            Ok(source) => (0, source),
            Err(error) => (1, error),
        };
        let call = vesper_port_abi::HostCall::new().str(source);
        // SAFETY: this entry accepts one `in Str` and returns a live sequence
        // of `u8` from the JIT runtime. `HostCall` copies and frees it.
        let actual: Vec<u8> = unsafe {
            call.seq(JIT_RUNTIME, |words| {
                front().usage_modes.call(words).unwrap()
            })
        };
        assert_eq!(actual.first().copied(), Some(status), "{source:?}");
        assert_eq!(
            String::from_utf8_lossy(&actual[1..]),
            expected,
            "{source:?}"
        );
    };
    for source in fixtures {
        compare(source);
    }
    compare(&" ".repeat(parser::ParseLimits::default().max_source_bytes + 1));
}

/// `parser::parse_template_cst` (sugar template scopes) against
/// `@vesper/front`'s `parse_template_tables`: for the source itself and
/// for it as the body of `flow::render`'s wrapper function.
fn compare_template(source: &str) -> Option<String> {
    for text in [
        source.to_owned(),
        format!("fn template_body() {{{source}\n}}"),
    ] {
        let rust = match parser::parse_template_cst(&text) {
            Ok(parse) => parse_rows(&parse),
            Err(limit) => Tables {
                diagnostics: vec![(3, 0, 0, limit.to_string())],
                ..Tables::default()
            },
        };
        let vesper = tables_from_words(&call_words(&front().template, &text, &[]));
        if rust != vesper {
            return Some(format!(
                "template scopes: {}",
                first_difference(&text, &rust, &vesper)
            ));
        }
    }
    None
}

/// Sources that exercise the surface grammar: sugar declarations with
/// every sort, hole and repetition form, phrases with heads,
/// continuations and `ghost`, pattern phrases, pipelines with
/// placeholders, dotted operators, tagged literals, expression macros and
/// script CLI declarations, with their error paths.
const SURFACE_CASES: &[&str] = &[
    "fn f() { x .+%= y; x .+% = y; a +%= b .*%= c; s.n |> g -%= 1; a .-%=~> b; }",
    "sugar unless: stmt { rule (unless $c:expr $body:block) => { if !$c $body } }\nfn f(x: bool) { unless x { g(); } }",
    "pub sugar twice: expr { rule (twice $e:expr) => { $e + $e } } fn f() -> i64 { twice 3 }",
    "@lean_notation sugar n: expr { rule (n $x:ident) => { $x } }",
    "@other sugar n: expr { rule (n $x:ident) => { $x } }",
    "sugar s: bogus { rule (s) => { } }",
    "sugar s: stmt { }",
    "sugar s: stmt { rule () => { } }",
    "sugar s: stmt emits eff [IO] { rule (s $e:expr) => { $e } }",
    "sugar s: stmt emits [IO] { rule (s $e:expr) => { $e } }",
    "sugar each: stmt { rule (each $( $x:expr ),* ) => { $( g($x); )* } }",
    "sugar each: stmt { rule (each $( $x:expr );+ ) => { } }",
    "sugar each: stmt { rule (each $( $x:expr ) ) => { } }",
    "sugar each: stmt { rule (each in $( $x:expr )* ) => { } }",
    "sugar seq: stmt { rule (seq $..body:stmts) => { $body } }",
    "sugar seq: stmt { rule (seq in $..body:stmts) => { } }",
    "sugar seq: stmt { rule (seq $..body:wrong) => { } }",
    "sugar h: stmt { rule (h $:expr) => { } }",
    "sugar h: stmt { rule (h $x:nonsense) => { } }",
    "sugar h: stmt { rule (h $x:tag_value) => { $x } }",
    "sugar json: tag { rule (json { $($k:expr: $v:tag_value),* }) => { } }",
    "sugar h: stmt { rule (h inout $x:place out $y:ident sink $z:expr) => { } }",
    "sugar h: stmt { rule (h [$x:ty] {$b:block} ($p:pat)) => { [ ( { } ) ] } }",
    "sugar h: stmt { rule (h ($x:ty) => { }",
    "sugar h: stmt { rule (h $Src:ident) => { } rule (h $x:scope) => { } }",
    "sugar pipe: infix(`|>`, pipeline, left) { rule ($a:expr |> $b:expr) => { $b($a) } }",
    "sugar dot: infix(`.+`, additive, right) { rule ($a:expr .+ $b:expr) => { $a + $b } }",
    "sugar bad: infix(`+`, additive, left) { rule ($a:expr) => { } }",
    "sugar bad: infix(`.*`, mult, sideways) { rule ($a:expr) => { } }",
    "sugar bad: infix(.*, additive, none) { rule ($a:expr) => { } }",
    "fn f() { with_lock m { g(); } }",
    "fn f() { with_lock(m) { g(); } else { h(); } }",
    "fn f() { retry 3 times { g(); } else { h(); } }",
    "fn f() { retry 3 times { g(); }\n else { h(); } }",
    "fn f() { guard x > 0 else { return; } }",
    "fn f() { guard table[i] > 0 { } }",
    "fn f() { scratch tmp[256] { use_it(tmp); } }",
    "fn f() { scratch tmp[256][4] { } }",
    "fn f() { ghost assert x { } }",
    "fn f() { ghost { } }",
    "fn f() { defer cleanup(); }",
    "fn f() { defer cleanup() }",
    "fn f() { atomically let x = load(p) in inout q { } }",
    "fn f() { use_buf out b { } }",
    "fn f() -> i64 { let v = measure { 1 + 2 }; v }",
    "fn f() -> i64 { measure x }",
    "fn f() { for x in xs { } loop { break; } region r { } }",
    "fn f() { if cond { } else { } }",
    "fn f() { handle E state s = with_lock m { 0 } in { } with { return x => x } }",
    "fn f() { handle E state s = 0 in { } with { return x => x } }",
    "fn f() { match v { point x y => 0, some(x) => 1, tagged{ a } => 2, -1 => 3, _ => 4 } }",
    "fn f() { match v { pair \"a\" => 0, pair (x, y) => 1, w 3 2.5 true false Upper => 2 } }",
    "fn f() { match v { x => 0 } }",
    "fn f() { let point x y = v; }",
    "fn f() -> i64 { xs |> map(_, g) |> sum() }",
    "fn f() -> i64 { xs |?> parse(_) }",
    "fn f() -> i64 { xs | > g(_) }",
    "fn f() -> i64 { g(_) }",
    "fn f() -> i64 { xs |> g(in _, _) }",
    "fn f() -> i64 { xs |> g(_ + 1) }",
    "fn f() -> i64 { a .+ b .* c .== d .< e }",
    "fn f() -> i64 { a .+= b .-> c .|| d .&& e ./ f .% g .^ h .<< i .>> j .| k .& l }",
    "fn f() -> i64 { a . + b }",
    "fn f() -> i64 { a.+?!~b }",
    "fn f() -> i64 { a.b.+c.d() }",
    "fn f() -> i64 { x = a .+ b |> g() }",
    "fn f() -> i64 { -a .+ b }",
    "fn f() -> i64 { sql\"select 1\" }",
    "fn f() -> i64 { bits{ a: 1 } }",
    "fn f() -> i64 { bits {a} }",
    "fn f() -> i64 { if bits{ a } { } }",
    "fn f() -> i64 { g(bits{ a }) }",
    "macro twice(x: Expr) -> expr { x + x }\nfn f() -> i64 { twice!(3) }",
    "macro twice(x: Expr -> expr { x }",
    "macro twice(x: Expr) -> expr { x",
    "fn f() -> i64 { twice!(1, 2,) }",
    "fn f() -> i64 { twice!(1, (2, 3), [4]) }",
    "fn f() -> i64 { twice!(if c { 1 } else { 2 }) }",
    "fn f() -> i64 { twice! 3 }",
    "fn f() { if twice!(x) { } }",
    "fn f() { for x in a |> g(_) { } }",
    "fn f() { for x in 0..n |> g(_) { } }",
    "fn f() -> i64 { [measure { 1 }, bits{ 2 }] }",
    "fn f() -> i64 { (measure { 1 }, 2) }",
    "fn f() -> i64 { xs[measure { 0 }] }",
    "fn f() -> i64 { xs[a..measure { 0 }] }",
    "with_tracing span { fn g() {} }",
    "pub fn g() {} model m { } trait t { }",
    "sugar a: item { rule (a) => { } }\nsugar b: tag { rule (b) => { } }",
    "test { sugar t: stmt { rule (t) => { } } fn g() { t { } } }\nfn f() {}",
    "test { test { fn g() {} } }",
    "test { fn break() {} }\nfn f() { break; }",
    "fn f() { `x` }",
    "fn f() { a ` b }",
    "sugar s: stmt { rule (s `x` $e:expr) => { `y` } }",
    "fn f() { defer { }",
    "fn f() { defer ( }",
    "fn f() { with_lock m { ( } ] }",
    "fn f() { g(]) }",
    "fn _() { _ }",
    "fn f() { let x = _; }",
    "fn f() { linear x { } state y { } with z { } eff w { } }",
    "/// Options\n@cli\nstruct Config { count: i8 is -4..=12, quiet: bool }",
    "@cli copy struct Config { count: i8 /* bound */ is -12..=-4 @@copy }",
    "@cli struct Config { count: i8 is 0..8 }",
    "@cli struct Config { count: i8 is 0..= }",
    "@cli struct Config[T] { input: T }",
    "@cli fn f() {}",
    "@ /* space */ cli struct Config { count: i8 }",
    "struct Config { count: i8 is 0..=8 }",
];

/// The surface profile of `@vesper/front` against the Rust surface
/// parser on the sugar corpus, with and without test blocks.
#[test]
fn surface_profile_matches_on_the_sugar_corpus() {
    let mut cases: Vec<String> = SURFACE_CASES.iter().map(|s| s.to_string()).collect();
    for file in [
        "crates/vesper-syntax/tests/sugar_expand.rs",
        "crates/vesper-syntax/tests/sugar_surface.rs",
        "crates/vesper-syntax/tests/source_macro_syntax.rs",
        "crates/vesper-syntax/tests/recovery_parser.rs",
        "crates/vesper-syntax/src/sugar_expand.rs",
        "crates/vesper-syntax/src/sugar_expand/hygiene.rs",
        "crates/vesper-syntax/src/sugar_expand/matcher.rs",
        "crates/vesper-syntax/src/sugar_expand/scope.rs",
        "crates/vesper-syntax/src/sugar_expand/template.rs",
        "crates/vesper-syntax/src/macro_source.rs",
        "src/forge_frontend/sugar.rs",
        "src/packages/sugar.rs",
        "tests/forge_cli.rs",
        "crates/vesper-cli-tests/tests/forge_cli.rs",
        "tests/fmt_cli.rs",
        "tests/package_paths.rs",
    ] {
        if let Ok(text) = std::fs::read_to_string(root().join(file)) {
            cases.extend(rust_string_literals(&text));
        }
    }
    // Each surface node kind (208-226 but 219) occurs in the corpus.
    let mut seen = std::collections::BTreeSet::new();
    for source in &cases {
        for row in rust_surface(source, sugar_limits(), true).nodes {
            seen.insert(row[0]);
        }
    }
    let missing: Vec<u64> = (208..=226)
        .filter(|k| *k != 219 && !seen.contains(k))
        .collect();
    assert!(
        missing.is_empty(),
        "surface node kinds never parsed: {missing:?}"
    );
    let mut failures = vec![];
    for (i, source) in cases.iter().enumerate() {
        for include_tests in [false, true] {
            if let Some(d) = compare_surface(source, sugar_limits(), include_tests) {
                let shown: String = source.chars().take(160).collect();
                failures.push(format!("case {i} (tests: {include_tests}) {shown:?}: {d}"));
            }
        }
        if let Some(d) = compare_template(source) {
            let shown: String = source.chars().take(160).collect();
            failures.push(format!("case {i} {shown:?}: {d}"));
        }
    }
    if !under_bazel() {
        assert!(cases.len() >= 300, "{} surface sources", cases.len());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every repository `.ves` file parses the same in the surface profile.
#[test]
fn surface_profile_matches_on_repository_sources() {
    let files = repository_sources();
    let mut failures = vec![];
    for (i, path) in files.iter().enumerate() {
        let Ok(source) = std::fs::read_to_string(path) else {
            continue;
        };
        if let Some(d) = compare_surface(&source, sugar_limits(), i % 2 == 0) {
            failures.push(format!(
                "{}: {d}",
                path.strip_prefix(root()).unwrap_or(path).display()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} sources differ:\n{}",
        failures.len(),
        files.len(),
        failures.join("\n")
    );
}

/// Surface fragments for the fuzzed corpus: sugar words, holes, quoted
/// operators, pipelines and macro calls.
const SURFACE_FRAGMENTS: &[&str] = &[
    "sugar",
    "rule",
    "=>",
    "$",
    "$x:expr",
    "$..b:stmts",
    "$(",
    ")*",
    ")+",
    "`",
    "`|>`",
    "|>",
    "|?>",
    ".+",
    ".*",
    ".==",
    "_",
    "m!(",
    "macro",
    "ghost",
    "infix(",
    "emits",
    "bits{",
    "sql\"q\"",
    "with_lock m {",
    "retry 3 {",
    "} else {",
    "\n",
    "{",
    "}",
    "(",
    ")",
    "[",
    "]",
    ";",
    ",",
    "let",
    "in",
    "out",
    "sink",
    "inout",
    "test {",
    "pub",
    "@lean_notation",
];

/// Edited sugar sources and surface token soup.
#[test]
fn surface_profile_matches_on_the_fuzzed_corpus() {
    let mut bases: Vec<String> = SURFACE_CASES.iter().map(|s| s.to_string()).collect();
    for file in [
        "crates/vesper-syntax/tests/sugar_expand.rs",
        "crates/vesper-syntax/tests/sugar_surface.rs",
    ] {
        if let Ok(text) = std::fs::read_to_string(root().join(file)) {
            bases.extend(rust_string_literals(&text));
        }
    }
    let rounds: usize = std::env::var("VESPER_FRONT_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let mut rng = Rng(0x5355_5246_4143_4531);
    let mut failures = vec![];
    for round in 0..rounds {
        let source = match round % 4 {
            3 => {
                let n = 1 + rng.below(60);
                let mut s = String::new();
                for _ in 0..n {
                    s.push_str(SURFACE_FRAGMENTS[rng.below(SURFACE_FRAGMENTS.len())]);
                    if rng.below(3) != 0 {
                        s.push(' ');
                    }
                }
                s
            }
            _ => {
                let base = rng.below(bases.len());
                let mut s = mutate(&mut rng, &bases[base]);
                if rng.below(2) == 0 {
                    let at = rng.below(s.len() + 1);
                    if s.is_char_boundary(at) {
                        s.insert_str(at, SURFACE_FRAGMENTS[rng.below(SURFACE_FRAGMENTS.len())]);
                    }
                }
                s
            }
        };
        let include_tests = round % 3 == 0;
        if let Some(d) = compare_surface(&source, sugar_limits(), include_tests)
            .or_else(|| compare_template(&source))
        {
            let shown: String = source.chars().take(200).collect();
            failures.push(format!(
                "round {round} (tests: {include_tests}) {shown:?}: {d}"
            ));
            if failures.len() >= 10 {
                break;
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Explicit limits in the surface profile: out of range, an oversized
/// source, and token, diagnostic and depth caps.
#[test]
fn surface_profile_matches_under_explicit_limits() {
    let deep = format!("fn f() {{ with_lock m {} }}", "{ ".repeat(140));
    let many = "fn f() { defer ( }\n".repeat(200);
    let sources = [
        SURFACE_CASES[0],
        SURFACE_CASES[9],
        deep.as_str(),
        many.as_str(),
        "",
    ];
    let grid = [
        (16usize, 8usize, 4usize),
        (1 << 20, 3, 2),
        (1 << 20, 65_536, 1),
        (1 << 20, 65_536, 128),
        (0, 65_536, 128),
        (1 << 24, 65_536, 128),
        (1 << 20, 0, 128),
    ];
    let mut failures = vec![];
    for source in sources {
        for (bytes, tokens, diagnostics) in grid {
            let limits = parser::ParseLimits {
                max_source_bytes: bytes,
                max_tokens: tokens,
                max_diagnostics: diagnostics,
                ..Default::default()
            };
            if let Some(d) = compare_surface(source, limits, false) {
                let shown: String = source.chars().take(80).collect();
                failures.push(format!("{shown:?} {bytes}/{tokens}/{diagnostics}: {d}"));
            }
        }
    }
    // Template scopes at the depth limit: nested phrase bodies, tagged
    // payloads and phrase operands are blocks there.
    let phrases = format!("fn f() {{ {} }}", "with_lock m { ".repeat(70));
    let tagged = format!("fn f() {{ {} }}", "bits{ ".repeat(70));
    let heads = format!("fn f() {{ {} }}", "retry (g(".repeat(45));
    for source in [deep.as_str(), &phrases, &tagged, &heads, &many] {
        if let Some(d) = compare_template(source) {
            let shown: String = source.chars().take(80).collect();
            failures.push(format!("{shown:?}: {d}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Surface profile speed over the repository sources and the sugar corpus:
/// Rust (`parse_surface_cst` and its rows) against the Vesper tables, in
/// alternating rounds. Run with `--ignored --nocapture` on a release build.
#[test]
#[ignore]
fn surface_profile_speed() {
    let mut sources: Vec<String> = repository_sources()
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect();
    sources.extend(SURFACE_CASES.iter().map(|s| s.to_string()));
    let limits = sugar_limits();
    let time = |rust: bool| {
        let start = std::time::Instant::now();
        let mut n = 0usize;
        for s in &sources {
            let t = if rust {
                rust_surface(s, limits, false)
            } else {
                vesper_surface(s, limits, false)
            };
            n += t.nodes.len();
        }
        std::hint::black_box(n);
        start.elapsed().as_secs_f64()
    };
    time(true);
    time(false);
    let mut ratios = vec![];
    for round in 0..20 {
        let (r, v) = if round % 2 == 0 {
            let r = time(true);
            (r, time(false))
        } else {
            let v = time(false);
            (time(true), v)
        };
        ratios.push(v / r);
    }
    ratios.sort_by(f64::total_cmp);
    println!(
        "surface profile, {} sources: Vesper/Rust median {:.3}x, range {:.3}x..{:.3}x",
        sources.len(),
        ratios[ratios.len() / 2],
        ratios[0],
        ratios[ratios.len() - 1]
    );
}

// ---------------------------------------------------------------- source macros

use vesper_syntax::macro_source;

/// `macro_source::Error` as `MacroError::code` (source_macro.ves).
fn macro_error_code(e: &macro_source::Error) -> u64 {
    use macro_source::{ErrorKind as E, Resource as R};
    match e.kind {
        E::InvalidLimits => 1,
        E::Lexical => 2,
        E::Syntax => 3,
        E::Unsupported => 4,
        E::UnknownMacro => 5,
        E::Arity => 6,
        E::DuplicateName => 7,
        E::ForeignId => 8,
        E::Allocation => 9,
        E::Budget(r) => {
            10 + match r {
                R::Source => 0,
                R::Tokens => 1,
                R::Macros => 2,
                R::Functions => 3,
                R::Invocations => 4,
                R::Parameters => 5,
                R::Depth => 6,
                R::Metadata => 7,
                R::Work => 8,
            }
        }
    }
}

/// `macro_source::parse` as the rows of `macro_source_tables`.
fn rust_macro_rows(source: &str, limits: macro_source::Limits) -> Vec<u64> {
    let w = |n: usize| n as u64;
    let parsed = match macro_source::parse(source, limits) {
        Ok(parsed) => parsed,
        Err(e) => {
            let [s, e2] = span_words(e.span.as_ref());
            return vec![macro_error_code(&e), s, e2];
        }
    };
    let (mut defs, mut params, mut funs, mut names, mut invs, mut args) =
        (vec![], vec![], vec![], vec![], vec![], vec![]);
    for d in parsed.definitions() {
        defs.extend([
            w(d.name_span.start),
            w(d.name_span.end),
            w(d.quote_span.start),
            w(d.quote_span.end),
            w(d.span.start),
            w(d.span.end),
            w(params.len() / 4),
            w(d.parameters.len()),
        ]);
        for p in &d.parameters {
            params.extend([
                w(p.name_span.start),
                w(p.name_span.end),
                w(p.span.start),
                w(p.span.end),
            ]);
        }
    }
    let mut first_invocation = 0;
    for f in parsed.functions() {
        let spans = parsed.parameter_name_spans(f.id).unwrap();
        funs.extend([
            w(f.span.start),
            w(f.span.end),
            w(f.body_span.start),
            w(f.body_span.end),
            w(first_invocation),
            w(f.invocations.len()),
            w(names.len() / 2),
            w(spans.len()),
        ]);
        first_invocation += f.invocations.len();
        for s in spans {
            names.extend([w(s.start), w(s.end)]);
        }
    }
    for i in parsed.invocations() {
        invs.extend([
            w(i.definition.index()),
            w(i.function.index()),
            w(i.name_span.start),
            w(i.name_span.end),
            w(i.span.start),
            w(i.span.end),
            w(args.len() / 2),
            w(i.arguments.len()),
        ]);
        for a in &i.arguments {
            args.extend([w(a.start), w(a.end)]);
        }
    }
    let mut out = vec![
        0,
        w(defs.len() / 8),
        w(params.len() / 4),
        w(funs.len() / 8),
        w(names.len() / 2),
        w(invs.len() / 8),
        w(args.len() / 2),
        w(parsed.tokens().len()),
    ];
    for rows in [defs, params, funs, names, invs, args] {
        out.extend(rows);
    }
    out
}

/// The packed limit words of `macro_source_tables` (0 keeps a default).
fn pack_macro_limits(l: macro_source::Limits) -> (u64, u64) {
    let d = macro_source::Limits::default();
    assert_eq!(l.max_source_bytes, d.max_source_bytes);
    let w = |n: usize| n as u64;
    let a = w(l.max_work) | w(l.max_metadata_bytes) << 32;
    let b = w(l.max_tokens)
        | w(l.max_macros) << 17
        | w(l.max_functions) << 25
        | w(l.max_invocations) << 36
        | w(l.max_parameters) << 49
        | w(l.max_depth) << 55;
    (a, b)
}

fn compare_macro(source: &str, limits: macro_source::Limits) -> Option<String> {
    let rust = rust_macro_rows(source, limits);
    let (a, b) = pack_macro_limits(limits);
    let vesper = call_words(&front().macros, source, &[a, b]);
    (rust != vesper).then(|| {
        let at = rust
            .iter()
            .zip(&vesper)
            .position(|(r, v)| r != v)
            .unwrap_or(rust.len().min(vesper.len()));
        format!(
            "rows differ at {at}: Rust {:?} Vesper {:?}",
            &rust[at.saturating_sub(2)..rust.len().min(at + 6)],
            &vesper[at.saturating_sub(2)..vesper.len().min(at + 6)]
        )
    })
}

/// The surface profile with the expression macro check
/// (`parse_surface_with_test_mode`) as rows.
fn rust_macro_surface(source: &str, include_tests: bool) -> Tables {
    match parser::parse_surface_with_test_mode(source, sugar_limits(), include_tests) {
        Ok(parse) => tree_rows(&parse.syntax(), &parse.diagnostics),
        Err(limit) => Tables {
            diagnostics: vec![(3, 0, 0, limit.to_string())],
            ..Tables::default()
        },
    }
}

fn compare_macro_surface(source: &str, include_tests: bool) -> Option<String> {
    let limits = sugar_limits();
    let rust = rust_macro_surface(source, include_tests);
    let bytes = limits.max_source_bytes as u64 | u64::from(include_tests) << 32 | 1 << 33;
    let counts = limits.max_tokens as u64 | (limits.max_diagnostics as u64) << 32;
    let vesper = tables_from_words(&call_words(&front().surface, source, &[bytes, counts]));
    (rust != vesper).then(|| first_difference(source, &rust, &vesper))
}

/// The source macro cases: the macro parser test suites' strings and the
/// repository sources that spell a macro call or `quote`.
fn macro_cases() -> Vec<String> {
    let mut cases = vec![];
    for file in [
        "crates/vesper-syntax/tests/source_macro_syntax.rs",
        "crates/vesper-syntax/tests/source_macro_parameters.rs",
        "crates/vesper-syntax/tests/source_macro_tuples.rs",
        "crates/vesper-fmt/tests/macro_source.rs",
    ] {
        if let Ok(text) = std::fs::read_to_string(root().join(file)) {
            cases.extend(rust_string_literals(&text));
        }
    }
    for path in repository_sources() {
        if let Ok(text) = std::fs::read_to_string(&path)
            && (text.contains("quote") || text.contains("!("))
        {
            cases.push(text);
        }
    }
    cases
}

/// Runs `f` on a thread with a 64 MiB stack: the debug build of the Rust
/// surface parser recurses deeper than the default test stack on some
/// edited sources.
fn big_stack(f: fn()) {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

/// The metadata budget charges the sizes of these Rust records
/// (source_macro.ves `SIZE_*`).
#[test]
fn source_macro_record_sizes_are_the_charged_ones() {
    use std::mem::size_of;
    assert_eq!(size_of::<macro_source::MacroDefinition>(), 112);
    assert_eq!(size_of::<macro_source::MacroParameter>(), 32);
    assert_eq!(size_of::<macro_source::SourceFunction>(), 352);
    assert_eq!(size_of::<Vec<std::ops::Range<usize>>>(), 24);
    assert_eq!(size_of::<macro_source::InvocationId>(), 40);
    assert_eq!(size_of::<macro_source::Invocation>(), 176);
    assert_eq!(size_of::<std::ops::Range<usize>>(), 16);
    assert_eq!(size_of::<vesper_syntax::lexer::TokenKind>(), 2);
    assert_eq!(size_of::<vesper_syntax::lexer::Token>(), 24);
}

/// `macro_source::parse` and the surface macro check on the macro test
/// strings and repository macro sources, under the default limits and
/// tight ones.
#[test]
fn source_macros_match_macro_source_parse() {
    big_stack(source_macros_match_macro_source_parse_body);
}

fn source_macros_match_macro_source_parse_body() {
    let cases = macro_cases();
    assert!(cases.len() >= 60, "{} cases", cases.len());
    let d = macro_source::Limits::default();
    let tight = [
        d,
        macro_source::Limits {
            max_work: 20_000,
            ..d
        },
        macro_source::Limits {
            max_metadata_bytes: 60_000,
            ..d
        },
        macro_source::Limits {
            max_macros: 1,
            max_parameters: 1,
            max_depth: 4,
            ..d
        },
        macro_source::Limits {
            max_functions: 1,
            max_invocations: 1,
            max_tokens: 64,
            ..d
        },
    ];
    let mut failures = vec![];
    let mut accepted = 0;
    for (i, source) in cases.iter().enumerate() {
        for (j, limits) in tight.iter().enumerate() {
            if j == 0 && macro_source::parse(source, *limits).is_ok() {
                accepted += 1;
            }
            if let Some(diff) = compare_macro(source, *limits) {
                let shown: String = source.chars().take(120).collect();
                failures.push(format!("case {i} limits {j} {shown:?}: {diff}"));
            }
        }
        if let Some(diff) = compare_macro_surface(source, i % 2 == 0) {
            let shown: String = source.chars().take(120).collect();
            failures.push(format!("case {i} surface {shown:?}: {diff}"));
        }
        if failures.len() >= 10 {
            break;
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(accepted >= 20, "{accepted} accepted");
}

/// Edited macro sources and macro token soup.
#[test]
fn source_macros_match_on_the_fuzzed_corpus() {
    big_stack(source_macros_match_on_the_fuzzed_corpus_body);
}

fn source_macros_match_on_the_fuzzed_corpus_body() {
    let bases = macro_cases();
    const MACRO_FRAGMENTS: &[&str] = &[
        "macro",
        "quote",
        "expr",
        "$",
        "$x",
        "!",
        "m!(",
        "(",
        ")",
        "{",
        "}",
        ",",
        ";",
        ":",
        "->",
        "let",
        "fn",
        "struct",
        "copy",
        "test {",
        "::",
        "1",
        "\"s\"",
        "true",
        "in",
        "inout",
        "x",
        "y",
        "<T>",
        ".f",
        "where T: Eq",
    ];
    let rounds: usize = std::env::var("VESPER_FRONT_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2000);
    let mut rng = Rng(0x4d41_4352_4f53_5243);
    let mut failures = vec![];
    for round in 0..rounds {
        let source = if round % 4 == 3 {
            let n = 1 + rng.below(50);
            let mut s = String::new();
            for _ in 0..n {
                s.push_str(MACRO_FRAGMENTS[rng.below(MACRO_FRAGMENTS.len())]);
                if rng.below(3) != 0 {
                    s.push(' ');
                }
            }
            s
        } else {
            let base = rng.below(bases.len());
            let mut s = mutate(&mut rng, &bases[base]);
            if rng.below(2) == 0 {
                let at = rng.below(s.len() + 1);
                if s.is_char_boundary(at) {
                    s.insert_str(at, MACRO_FRAGMENTS[rng.below(MACRO_FRAGMENTS.len())]);
                }
            }
            s
        };
        let diff = compare_macro(&source, macro_source::Limits::default())
            .or_else(|| compare_macro_surface(&source, round % 3 == 0));
        if let Some(d) = diff {
            let shown: String = source.chars().take(200).collect();
            failures.push(format!("round {round} {shown:?}: {d}"));
            if failures.len() >= 10 {
                break;
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
