//! Self-hosting SH5 lane 14 (#1337): test discovery of `vesper test` in
//! Vesper (`packages/vesper-test-runner`) against the Rust implementation
//! (`vesper::test_discovery::{rust_case_rows, rust_discover}`), over every
//! `.ves` file of the repository, the inline sources of the runner's test
//! suites and mutants of both that add `@test`, `@test_case`, `// @test` and
//! `// @case` attributes. The `@case` rows (with the expanded source) and
//! every discovered test (name, span, harness plan and raw pins) or error
//! message must be equal.
//!
//! `TEST_RUNNER_SPEED=1` runs the ABBA timing of the ignored test.

#[path = "common/flip_gate.rs"]
mod flip_gate;
#[path = "common/test_runner_words.rs"]
mod words;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use vesper::ast::Item;
use vesper::check::World;
use vesper::test_discovery::{CaseRow, CaseRows, Discovered, rust_case_rows, rust_discover};
use vesper::{check, native, packages, parser};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

// ------------------------------------------------------------------ package

struct Entry(native::WordFunction);

impl Entry {
    /// Calls an entry taking `in Str` and returning `ChunkSeq[u64]`.
    fn words(&self, input: &[u8]) -> Vec<u64> {
        let s = [input.len() as u64, 0, input.as_ptr() as u64];
        // SAFETY: the entry takes one `in Str`, passed as the address of
        // its three words `{len, 0, data}`, which live across the call, as
        // does `input`.
        let handle = unsafe { self.0.call(&[s.as_ptr() as u64]) }.unwrap();
        // SAFETY: `handle` is the live sequence header the entry returned,
        // whose `data` holds `len` packed u64 elements.
        let words = unsafe {
            let header = handle as *const u64;
            let len = *header as usize;
            let data = *header.add(2) as *const u64;
            if len == 0 {
                vec![]
            } else {
                std::slice::from_raw_parts(data, len).to_vec()
            }
        };
        vesper::seq::native_runtime::vesper_seq_free(handle);
        words
    }
}

struct Runner {
    case_rows: Entry,
    discover: Entry,
    verify_expect_error: Entry,
    format_test_case_pin: Entry,
    is_cacheable: Entry,
    anvil_suite_human: Entry,
    verdict_cache_key_hex: Entry,
    format: u64,
}

fn world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let assembled = packages::load(&repo().join("packages/vesper-test-runner")).unwrap();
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
        checked.world
    })
}

fn runner(optimize: bool) -> Runner {
    let w = world();
    let entry = |name: &str| {
        Entry(
            native::WordFunction::compile(w, name, optimize)
                .unwrap_or_else(|e| panic!("{name}: {e}")),
        )
    };
    let format = native::WordFunction::compile(w, "format", optimize).unwrap();
    // SAFETY: `format` takes nothing and returns a word.
    let format = unsafe { format.call(&[]) }.unwrap();
    Runner {
        case_rows: entry("case_rows_str"),
        discover: entry("discover_str"),
        verify_expect_error: entry("verify_expect_error_str"),
        format_test_case_pin: entry("format_test_case_pin_str"),
        is_cacheable: entry("is_cacheable_str"),
        anvil_suite_human: entry("anvil_suite_human_str"),
        verdict_cache_key_hex: entry("verdict_cache_key_hex_str"),
        format,
    }
}

fn optimized() -> &'static Runner {
    static RUNNER: OnceLock<Runner> = OnceLock::new();
    RUNNER.get_or_init(|| runner(true))
}

impl Runner {
    fn case_rows(&self, source: &str, module: &vesper::ast::Module) -> Result<CaseRows, String> {
        let input = words::case_rows_input(source, module);
        words::decode_case_rows(source, &self.case_rows.words(&input))
    }

    fn discover(
        &self,
        source: &str,
        items: &[Item],
        cases: &[CaseRow],
    ) -> Result<Vec<Discovered>, String> {
        let input = words::discover_input(source, items, cases);
        words::decode_discover(&self.discover.words(&input))
    }
}

// ------------------------------------------------------------------ corpus

/// The runner's source limit (`MAX_SOURCE_BYTES` in src/test_runner.rs).
const MAX_SOURCE_BYTES: usize = 512 * 1024;

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.path());
    for e in entries {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if matches!(&*name, "target" | ".git" | "node_modules") || name.starts_with("bazel-") {
                continue;
            }
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "ves") {
            out.push(p);
        }
    }
}

/// The raw string literals (`r#"..."#`) of a Rust test file: the inline
/// sources of the runner's test suites.
fn raw_strings(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(at) = rest.find("r#\"") {
        let body = &rest[at + 3..];
        let Some(end) = body.find("\"#") else {
            break;
        };
        out.push(body[..end].to_string());
        rest = &body[end + 2..];
    }
    out
}

/// Attribute rows the mutants insert before a function: every key of
/// `@test(...)` with good and bad values, `@test_case` pins of every value
/// kind, `// @test` markers and `// @case` rows (good, malformed and
/// duplicated).
const ATTRS: &[&str] = &[
    "@test\n",
    "@test(cases = 3)\n",
    "@test(expect_error = E0302, primary = \"linear\", related = \"moved here\")\n",
    "@test(expect_error = \"E0401\", span = \"x\")\n",
    "@test(sim_schedules = 4, fault_profile = TornWalSector, seed = 9)\n",
    "@test(fault_profile = \"Custom\\tProfile\")\n",
    "@test(fault_profile = ClockSkew, max_stack = 384)\n",
    "@test(fault_profile = NetPartition)\n",
    "@test(max_cycles = 0x1_000, zero_alloc = true)\n",
    "@test(zero_alloc = 1, cases = -1, max_stack = \"no\")\n",
    "@test(cases = 4294967301, sim_schedules = 18446744073709551615)\n",
    "@test(cases = 340282366920938463463374607431768211455)\n",
    "@test(= 3, cases 4, , primary = (1, 2), 5 = x)\n",
    "@test(expect_error = E0302\n",
    "@test_case(1, 2)\n",
    "@test_case(-7, 0xFF, 1_000, -0)\n",
    "@test_case(a = 1, b = true, c = -2.5, d = 1.0e3)\n",
    "@test_case(\"s\\\"q\\n\\\\\\0\\x\", 'c', Foo::Bar, (1, [2, 3]), {})\n",
    "@test_case(170141183460469231731687303715884105727, -170141183460469231731687303715884105727)\n",
    "@test_case(170141183460469231731687303715884105728, 99999999999999999999999999999999999999999)\n",
    "@test_case(\"\\u{1b}\u{7f}\u{85}é\u{301}\")\n",
    "@test_case\n",
    "@test_case(x = )\n",
    "@test_case(1, 2\n",
    "@fip\n@test\n",
    "pub @test\n",
    "@test\n@test_case(1)\n@test_case(2)\n",
    "// @test\n",
    "//@test(cases = 2)\n",
    "/// @test: documented\n",
    "// @testing\n",
    "// @case one()\n",
    "// @case one(1, 2)\n// @case two(3)\n",
    "// @case one()\n// @case one()\n",
    "// @case 9bad()\n",
    "// @case nobrackets\n",
    "// @case open(\n",
    "// @case\u{a0}spaced()\n",
    "// @casefoo()\n",
    "// @case\n",
    "// @case la bel()\n",
    "// @case _ok_2(x, y)   \n",
    "@case(one())\n",
    "// @case old(1)\n@case(new((2, 3)))\n",
    "@case(duplicate())\n@case(duplicate())\n",
];

/// Attribute rows each source's mutants take: source `i` takes rows
/// `i * MUTANTS_PER_SOURCE..`, so the corpus covers every row many times.
const MUTANTS_PER_SOURCE: usize = 2;

/// Mutants of the `i`-th source: attribute rows inserted at the line start
/// of its functions, cycling through the functions.
fn mutants(i: usize, source: &str) -> Vec<String> {
    let starts: Vec<usize> = source
        .match_indices("fn ")
        .map(|(i, _)| i)
        .filter(|&i| i == 0 || source.as_bytes()[i - 1] == b'\n')
        .collect();
    if starts.is_empty() {
        return vec![];
    }
    (0..MUTANTS_PER_SOURCE)
        .map(|k| {
            let attr = ATTRS[(i * MUTANTS_PER_SOURCE + k) % ATTRS.len()];
            let at = starts[(i + k) % starts.len()];
            format!("{}{attr}{}", &source[..at], &source[at..])
        })
        .collect()
}

struct Source {
    label: String,
    text: String,
}

fn corpus() -> &'static [Source] {
    static CORPUS: OnceLock<Vec<Source>> = OnceLock::new();
    CORPUS.get_or_init(|| {
        let root = repo();
        let mut files = vec![];
        for d in ["examples", "packages", "crates", "src", "tests"] {
            walk(&root.join(d), &mut files);
        }
        let mut out = vec![];
        for f in files {
            let Ok(text) = std::fs::read_to_string(&f) else {
                continue;
            };
            if text.len() > MAX_SOURCE_BYTES {
                continue;
            }
            let label = f
                .strip_prefix(&root)
                .unwrap_or(&f)
                .display()
                .to_string()
                .replace('\\', "/");
            out.push(Source { label, text });
        }
        for suite in [
            "crates/vesper-cli-tests/tests/test_runner_cli.rs",
            "crates/vesper-cli-tests/tests/anvil_cli.rs",
            "crates/vesper-cli-tests/tests/imported_source_tests.rs",
            "crates/vesper-syntax/src/test_attrs.rs",
            "src/test_runner.rs",
        ] {
            let Ok(text) = std::fs::read_to_string(root.join(suite)) else {
                continue;
            };
            for (i, s) in raw_strings(&text).into_iter().enumerate() {
                out.push(Source {
                    label: format!("{suite}#{i}"),
                    text: s,
                });
            }
        }
        let base = out.len();
        for i in 0..base {
            for (k, m) in mutants(i, &out[i].text).into_iter().enumerate() {
                let label = format!("{}~{k}", out[i].label);
                out.push(Source { label, text: m });
            }
        }
        out
    })
}

// ------------------------------------------------------------ differential

/// What the runner gives discovery for one source: the original source, the
/// case rows, and (when the rows' wrappers parse) the expanded items with
/// each wrapper's effects taken from its target (`prepare_tests`).
fn expanded_items(source: &str, rows: &CaseRows) -> Option<Vec<Item>> {
    let parsed = parser::parse_for_tests(source);
    let Some(expanded) = &rows.expanded else {
        return Some(parsed.module.items);
    };
    let mut lowered = parser::parse_for_tests(expanded);
    if !lowered.diagnostics.is_empty() {
        return None;
    }
    let first = parsed.module.items.len();
    for (row, index) in rows.rows.iter().zip(first..) {
        let Item::Function(target) = &parsed.module.items[row.function_index] else {
            return None;
        };
        let Some(Item::Function(f)) = lowered.module.items.get_mut(index) else {
            return None;
        };
        if f.span != row.generated
            || f.name != row.entry
            || !vesper::test_discovery::is_case_wrapper_body(f, &target.name)
        {
            return None;
        }
        f.result = target.result.clone();
        f.effects = target.effects.clone();
    }
    Some(lowered.module.items)
}

#[derive(Default, Debug)]
struct Tally {
    sources: usize,
    parsed: usize,
    with_rows: usize,
    discovered: usize,
    tests: usize,
    errors: usize,
    differ: usize,
}

fn run_differential(r: &Runner, stride: usize) -> Tally {
    let mut t = Tally::default();
    let mut shown = 0;
    for s in corpus().iter().step_by(stride) {
        t.sources += 1;
        let parsed = parser::parse_for_tests(&s.text);
        if !parsed.diagnostics.is_empty() {
            continue;
        }
        t.parsed += 1;
        let rust = rust_case_rows(&s.text, &parsed.module);
        let vesper = r.case_rows(&s.text, &parsed.module);
        if rust != vesper {
            t.differ += 1;
            if shown < 8 {
                shown += 1;
                eprintln!(
                    "case rows differ: {}\n  rust:   {rust:?}\n  vesper: {vesper:?}",
                    s.label
                );
            }
            continue;
        }
        let Ok(rows) = rust else {
            t.errors += 1;
            continue;
        };
        if !rows.rows.is_empty() {
            t.with_rows += 1;
        }
        let Some(items) = expanded_items(&s.text, &rows) else {
            continue;
        };
        t.discovered += 1;
        let rust = rust_discover(&s.text, &items, &rows.rows);
        let vesper = r.discover(&s.text, &items, &rows.rows);
        if rust != vesper {
            t.differ += 1;
            if shown < 8 {
                shown += 1;
                eprintln!(
                    "discovery differs: {}\n  rust:   {rust:?}\n  vesper: {vesper:?}",
                    s.label
                );
            }
            continue;
        }
        match rust {
            Ok(tests) => t.tests += tests.len(),
            Err(_) => t.errors += 1,
        }
    }
    eprintln!("{t:?}");
    t
}

#[test]
fn word_format_matches() {
    assert_eq!(optimized().format, words::FORMAT);
}

#[test]
fn named_case_attributes_match_rust() {
    let source = r#"
// @case legacy(0)
pub @case(first((1 + 2)))
@case(/* start */ second(4) /* end */)
fn probe(value: i64) -> bool { value >= 0 }
test {
    @case(nested(7))
    fn block_probe(value: i64) -> bool { value > 0 }
}
"#;
    let parsed = parser::parse_for_tests(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let expected = rust_case_rows(source, &parsed.module).unwrap();
    assert_eq!(
        expected
            .rows
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        [
            "probe::legacy",
            "probe::first",
            "probe::second",
            "block_probe::nested"
        ]
    );
    assert_eq!(optimized().case_rows(source, &parsed.module), Ok(expected));

    for (source, message) in [
        (
            "// @case same()\n@case(same())\nfn probe() {}",
            "duplicate test case 'probe::same'",
        ),
        (
            "@case(missing)\nfn probe() {}",
            "expected @case name(arguments)",
        ),
    ] {
        let parsed = parser::parse_for_tests(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let expected = rust_case_rows(source, &parsed.module).unwrap_err();
        assert!(expected.contains(message), "{expected}");
        assert_eq!(optimized().case_rows(source, &parsed.module), Err(expected));
    }
}

#[test]
fn escaped_attribute_strings_match_rust() {
    let source = r##"
@test
@test_case("\0\xE9\u{1F642}\'")
@test_case(r#"\n"#)
fn probe(in value: Str) -> bool { value.len() > 0 }
"##;
    let parsed = parser::parse_for_tests(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let expected = rust_discover(source, &parsed.module.items, &[]).unwrap();
    assert!(!expected.is_empty());
    assert_eq!(
        optimized().discover(source, &parsed.module.items, &[]),
        Ok(expected)
    );
}

#[test]
fn discovery_matches_rust_on_the_corpus() {
    let t = run_differential(optimized(), 1);
    assert_eq!(t.differ, 0, "{t:?}");
    // The corpus really exercises discovery: tests, rows and errors.
    assert!(t.tests > 300, "{t:?}");
    assert!(t.with_rows > 30, "{t:?}");
    assert!(t.errors > 30, "{t:?}");
}

/// The unoptimized build answers the same (the debug compiler's path), on
/// every thirteenth source.
#[test]
fn discovery_matches_rust_unoptimized() {
    let t = run_differential(&runner(false), 13);
    assert_eq!(t.differ, 0, "{t:?}");
}

/// The runner's own time: discovery of every corpus source, Rust against
/// the optimized Vesper build, best of six ABBA rounds.
#[test]
#[ignore = "timing; TEST_RUNNER_SPEED=1 cargo test --release --test self_host_test_runner -- --ignored"]
fn discovery_speed() {
    if std::env::var_os("TEST_RUNNER_SPEED").is_none() {
        return;
    }
    let r = optimized();
    let inputs: Vec<_> = corpus()
        .iter()
        .filter_map(|s| {
            let parsed = parser::parse_for_tests(&s.text);
            if !parsed.diagnostics.is_empty() {
                return None;
            }
            let rows = rust_case_rows(&s.text, &parsed.module).ok()?;
            let items = expanded_items(&s.text, &rows)?;
            Some((s, parsed.module, rows, items))
        })
        .collect();
    let time = |f: &mut dyn FnMut()| {
        let t = Instant::now();
        f();
        t.elapsed()
    };
    let rust = || {
        time(&mut || {
            for (s, module, rows, items) in &inputs {
                std::hint::black_box(rust_case_rows(&s.text, module).unwrap());
                std::hint::black_box(rust_discover(&s.text, items, &rows.rows).ok());
            }
        })
    };
    let vesper = || {
        time(&mut || {
            for (s, module, rows, items) in &inputs {
                std::hint::black_box(r.case_rows(&s.text, module).unwrap());
                std::hint::black_box(r.discover(&s.text, items, &rows.rows).ok());
            }
        })
    };
    if flip_gate::on() {
        let mut rust = rust;
        let mut vesper = vesper;
        flip_gate::pairs("test-discovery", &mut rust, &mut vesper);
        return;
    }
    let mut rs: Vec<Duration> = vec![];
    let mut vs: Vec<Duration> = vec![];
    for _ in 0..3 {
        rs.push(rust());
        vs.push(vesper());
        vs.push(vesper());
        rs.push(rust());
    }
    // The crossing alone: encoding every input (the result decode is a
    // copy of the words).
    let crossing = (0..3)
        .map(|_| {
            time(&mut || {
                for (s, module, rows, items) in &inputs {
                    std::hint::black_box(words::case_rows_input(&s.text, module));
                    std::hint::black_box(words::discover_input(&s.text, items, &rows.rows));
                }
            })
        })
        .min()
        .unwrap();
    eprintln!("encoding the inputs: {crossing:?}");
    let (rb, vb) = (*rs.iter().min().unwrap(), *vs.iter().min().unwrap());
    eprintln!(
        "ABBA discovery over {} sources: rust {rb:?} vesper {vb:?} ratio {:.2}",
        inputs.len(),
        vb.as_secs_f64() / rb.as_secs_f64()
    );
}

#[test]
fn verify_expect_error_matches_rust() {
    use vesper_test::{
        ExpectErrorOutcome, ExpectErrorSpec, ObservedDiagnostic, verify_expect_error,
    };

    fn encode_opt(w: &mut words::Words, opt: Option<&str>) {
        match opt {
            Some(s) => {
                w.word(1);
                w.text(s);
            }
            None => w.word(0),
        }
    }

    fn encode_input(spec: &ExpectErrorSpec, diags: &[ObservedDiagnostic]) -> Vec<u8> {
        let mut w = words::Words::default();
        w.text(&spec.code);
        encode_opt(&mut w, spec.message.as_deref());
        encode_opt(&mut w, spec.primary.as_deref());
        encode_opt(&mut w, spec.related.as_deref());
        w.word(diags.len() as u64);
        for d in diags {
            encode_opt(&mut w, d.code.as_deref());
            w.text(&d.message);
            w.text(&d.primary_text);
            w.word(d.related_texts.len() as u64);
            for r in &d.related_texts {
                w.text(r);
            }
        }
        w.finish()
    }

    struct WordReader<'a>(&'a [u64], usize);
    impl<'a> WordReader<'a> {
        fn word(&mut self) -> u64 {
            let v = self.0[self.1];
            self.1 += 1;
            v
        }
        fn text(&mut self) -> String {
            let len = self.word() as usize;
            let nwords = len.div_ceil(8);
            let mut bytes = Vec::with_capacity(nwords * 8);
            for _ in 0..nwords {
                bytes.extend_from_slice(&self.word().to_le_bytes());
            }
            bytes.truncate(len);
            String::from_utf8(bytes).unwrap()
        }
        fn opt_text(&mut self) -> Option<String> {
            if self.word() != 0 {
                Some(self.text())
            } else {
                None
            }
        }
        fn text_vec(&mut self) -> Vec<String> {
            let n = self.word() as usize;
            (0..n).map(|_| self.text()).collect()
        }
        fn diag(&mut self) -> ObservedDiagnostic {
            let code = self.opt_text();
            let message = self.text();
            let primary_text = self.text();
            let related_texts = self.text_vec();
            ObservedDiagnostic {
                code,
                message,
                primary_text,
                related_texts,
            }
        }
    }

    fn decode_outcome(words: &[u64]) -> ExpectErrorOutcome {
        let mut r = WordReader(words, 0);
        assert_eq!(r.word(), 0, "expected STATUS_OK");
        match r.word() {
            0 => ExpectErrorOutcome::Matched {
                code: r.text(),
                message: r.text(),
            },
            1 => ExpectErrorOutcome::NoDiagnostics,
            2 => {
                let n = r.word() as usize;
                let diagnostics = (0..n).map(|_| r.diag()).collect();
                ExpectErrorOutcome::UnexpectedParseError { diagnostics }
            }
            3 => ExpectErrorOutcome::CodeMismatch {
                expected: r.text(),
                observed_codes: r.text_vec(),
            },
            4 => ExpectErrorOutcome::PrimarySpanMismatch {
                code: r.text(),
                expected_primary: r.text(),
                observed_primary: r.text(),
            },
            5 => ExpectErrorOutcome::MessageMismatch {
                code: r.text(),
                expected_message: r.text(),
                observed_messages: r.text_vec(),
            },
            6 => ExpectErrorOutcome::RelatedSpanMismatch {
                code: r.text(),
                expected_related: r.text(),
                observed_related: r.text_vec(),
            },
            other => panic!("unexpected outcome tag {other}"),
        }
    }

    let diag_e0302 = ObservedDiagnostic {
        code: Some("E0302".into()),
        message: "unconsumed linear obligation `txn`".into(),
        primary_text: "early_return?".into(),
        related_texts: vec!["linear value `txn` created here".into()],
    };
    let diag_e0302_second = ObservedDiagnostic {
        code: Some("E0302".into()),
        message: "unconsumed linear obligation `other`".into(),
        primary_text: "second_site".into(),
        related_texts: vec!["created at line 2".into(), "moved at line 5".into()],
    };
    let diag_parse_coded = ObservedDiagnostic {
        code: Some("E0001".into()),
        message: "unexpected token".into(),
        primary_text: "let =".into(),
        related_texts: vec![],
    };
    let diag_parse_uncoded = ObservedDiagnostic {
        code: None,
        message: "syntax error".into(),
        primary_text: "??".into(),
        related_texts: vec![],
    };

    let cases: Vec<(ExpectErrorSpec, Vec<ObservedDiagnostic>)> = vec![
        // 1. NoDiagnostics
        (
            ExpectErrorSpec {
                code: "E0302".into(),
                message: None,
                primary: None,
                related: None,
            },
            vec![],
        ),
        // 2. UnexpectedParseError (uncoded + coded)
        (
            ExpectErrorSpec {
                code: "E0302".into(),
                message: None,
                primary: None,
                related: None,
            },
            vec![diag_e0302.clone(), diag_parse_uncoded.clone()],
        ),
        (
            ExpectErrorSpec {
                code: "E0302".into(),
                message: None,
                primary: None,
                related: None,
            },
            vec![diag_parse_coded.clone()],
        ),
        // 3. Expected parse error code matches when spec.code is E00xx or PARSE
        (
            ExpectErrorSpec {
                code: "E0001".into(),
                message: Some("unexpected".into()),
                primary: Some("let".into()),
                related: None,
            },
            vec![diag_parse_coded],
        ),
        // 4. CodeMismatch
        (
            ExpectErrorSpec {
                code: "E0401".into(),
                message: Some("effect".into()),
                primary: None,
                related: None,
            },
            vec![diag_e0302.clone()],
        ),
        // 5. MessageMismatch
        (
            ExpectErrorSpec {
                code: "E0302".into(),
                message: Some("missing substring".into()),
                primary: None,
                related: None,
            },
            vec![diag_e0302.clone(), diag_e0302_second.clone()],
        ),
        // 6. PrimarySpanMismatch
        (
            ExpectErrorSpec {
                code: "E0302".into(),
                message: Some("linear".into()),
                primary: Some("nonexistent_span".into()),
                related: None,
            },
            vec![diag_e0302.clone(), diag_e0302_second.clone()],
        ),
        // 7. RelatedSpanMismatch
        (
            ExpectErrorSpec {
                code: "E0302".into(),
                message: None,
                primary: Some("early_return".into()),
                related: Some("not_in_related".into()),
            },
            vec![diag_e0302.clone()],
        ),
        // 8. Matched on second diagnostic after first fails primary
        (
            ExpectErrorSpec {
                code: "E0302".into(),
                message: Some("unconsumed".into()),
                primary: Some("second_site".into()),
                related: Some("moved at line 5".into()),
            },
            vec![diag_e0302.clone(), diag_e0302_second],
        ),
        // 9. Matched with all constraints
        (
            ExpectErrorSpec {
                code: "E0302".into(),
                message: Some("txn".into()),
                primary: Some("early_return?".into()),
                related: Some("created here".into()),
            },
            vec![diag_e0302],
        ),
    ];

    let r = optimized();
    for (idx, (spec, diags)) in cases.iter().enumerate() {
        let rust_out = verify_expect_error(spec, diags);
        let input = encode_input(spec, diags);
        let words = r.verify_expect_error.words(&input);
        let vesper_out = decode_outcome(&words);
        assert_eq!(vesper_out, rust_out, "case {idx} diverged");
    }
}

#[test]
fn anvil_helpers_match_rust() {
    use vesper_test::{BudgetGate, HarnessPlan, TestMode, format_test_case_pin, is_cacheable};

    fn decode_text(words: &[u64]) -> String {
        assert_eq!(words[0], 0, "expected STATUS_OK");
        let len = words[1] as usize;
        let nwords = len.div_ceil(8);
        let mut bytes = Vec::with_capacity(nwords * 8);
        for &w in &words[2..2 + nwords] {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        bytes.truncate(len);
        String::from_utf8(bytes).unwrap()
    }

    let r = optimized();

    // 1. `format_test_case_pin`
    let pin_cases: Vec<(&str, Vec<String>)> = vec![
        ("", vec![]),
        ("   \t\n ", vec!["1".into(), "2".into()]),
        ("binary_search", vec![]),
        ("binary_search", vec!["42".into()]),
        (
            "parse_expr",
            vec!["\"a, b\"".into(), "-7".into(), "true".into()],
        ),
    ];
    for (idx, (fn_name, args)) in pin_cases.iter().enumerate() {
        let rust_pin = format_test_case_pin(fn_name, args);
        let mut w = words::Words::default();
        w.text(fn_name);
        w.word(args.len() as u64);
        for a in args {
            w.text(a);
        }
        let vesper_pin = decode_text(&r.format_test_case_pin.words(&w.finish()));
        assert_eq!(vesper_pin, rust_pin, "pin case {idx} diverged");
    }

    // 2. `is_cacheable` across all 16 combinations
    for mask in 0u8..16 {
        let ignore = (mask & 1) != 0;
        let requires_pmu = (mask & 2) != 0;
        let uses_nondeterministic_ffi = (mask & 4) != 0;
        let uses_ambient_host_io = (mask & 8) != 0;
        let plan = HarnessPlan {
            name: format!("test_{mask}"),
            primary_mode: TestMode::Unit,
            has_property_params: false,
            uses_simpulse: false,
            budget: BudgetGate {
                max_stack: Some(1024),
                max_cycles: requires_pmu.then_some(5000),
                zero_alloc: false,
                const_time: false,
                realtime: false,
            },
            expect_error: None,
            property_cases: 0,
            sim_schedules: 0,
            fault_profile: None,
            seed: 42,
            pinned_cases: vec![],
            fuel_limit: None,
            timeout_ms: None,
            ignore,
            uses_nondeterministic_ffi,
            uses_ambient_host_io,
        };
        let rust_cacheable = is_cacheable(&plan);
        let mut w = words::Words::default();
        w.word(u64::from(plan.ignore));
        w.word(u64::from(plan.budget.requires_pmu()));
        w.word(u64::from(plan.uses_nondeterministic_ffi));
        w.word(u64::from(plan.uses_ambient_host_io));
        let out = r.is_cacheable.words(&w.finish());
        assert_eq!(out[0], 0, "expected STATUS_OK");
        let vesper_cacheable = out[1] != 0;
        assert_eq!(
            vesper_cacheable, rust_cacheable,
            "is_cacheable mask {mask} diverged"
        );
    }
}

#[test]
fn anvil_suite_human_matches_rust() {
    use vesper_test::{
        AnvilSuiteReport, AnvilTestReport, LedgerObligationKind, LedgerReport, MutantKind,
        MutantOutcome, MutantPlan, MutantReport, MutantStatus, ObligationDelta, TestMode,
        VerdictStatus,
    };

    fn decode_text(words: &[u64]) -> String {
        assert_eq!(words[0], 0, "expected STATUS_OK");
        let len = words[1] as usize;
        let nwords = len.div_ceil(8);
        let mut bytes = Vec::with_capacity(nwords * 8);
        for &w in &words[2..2 + nwords] {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        bytes.truncate(len);
        String::from_utf8(bytes).unwrap()
    }

    fn mode_code(m: TestMode) -> u64 {
        match m {
            TestMode::Unit => 0,
            TestMode::Property => 1,
            TestMode::SimPulse => 2,
            TestMode::BudgetGate => 3,
            TestMode::ExpectError => 4,
        }
    }

    fn status_code(s: VerdictStatus) -> u64 {
        match s {
            VerdictStatus::Pass => 0,
            VerdictStatus::Fail => 1,
            VerdictStatus::Unsupported => 2,
        }
    }

    fn encode_suite(suite: &AnvilSuiteReport) -> Vec<u8> {
        let mut w = words::Words::default();
        w.word(suite.tests.len() as u64);
        for t in &suite.tests {
            w.text(&t.name);
            w.word(mode_code(t.mode));
            w.word(status_code(t.status));
            w.word(u64::from(t.cached));
            w.word(t.duration_us);
            match &t.message {
                Some(m) => {
                    w.word(1);
                    w.text(m);
                }
                None => w.word(0),
            }
            match &t.ledger {
                Some(l) if l.has_leaks() => {
                    w.word(1);
                    w.word(l.deltas.len() as u64);
                    for d in &l.deltas {
                        w.text(&d.kind.to_string());
                        w.word(d.leaked);
                    }
                }
                _ => w.word(0),
            }
            match &t.capsule_path {
                Some(c) => {
                    w.word(1);
                    w.text(c);
                }
                None => w.word(0),
            }
            match &t.suggested_pin {
                Some(p) => {
                    w.word(1);
                    w.text(p);
                }
                None => w.word(0),
            }
        }
        w.word(suite.total_duration_us);
        match &suite.mutation {
            Some(m) => {
                w.word(1);
                w.word(m.killed() as u64);
                w.word(m.survived() as u64);
                w.word(m.timed_out() as u64);
                w.word(m.ill_typed() as u64);
            }
            None => w.word(0),
        }
        w.finish()
    }

    fn mk_outcome(id: u32, status: MutantStatus) -> MutantOutcome {
        MutantOutcome {
            plan: MutantPlan {
                id,
                target_fn: "f".into(),
                kind: MutantKind::BoundaryFlip,
                description: "< -> <=".into(),
                span_start: 0,
                span_end: 1,
                impacted_tests: vec![],
            },
            status,
            killed_by: None,
            duration_us: 10,
        }
    }

    let cases: Vec<AnvilSuiteReport> = vec![
        AnvilSuiteReport::default(),
        AnvilSuiteReport {
            tests: vec![
                AnvilTestReport {
                    name: "unit_cached".into(),
                    mode: TestMode::Unit,
                    status: VerdictStatus::Pass,
                    cached: true,
                    duration_us: 0,
                    message: None,
                    ledger: Some(LedgerReport { deltas: vec![] }),
                    capsule_path: None,
                    suggested_pin: None,
                },
                AnvilTestReport {
                    name: "prop_fail".into(),
                    mode: TestMode::Property,
                    status: VerdictStatus::Fail,
                    cached: false,
                    duration_us: 1234,
                    message: Some("assertion failed".into()),
                    ledger: Some(LedgerReport {
                        deltas: vec![
                            ObligationDelta {
                                kind: LedgerObligationKind::VaultSecretSlot,
                                leaked: 1,
                            },
                            ObligationDelta {
                                kind: LedgerObligationKind::Custom("arena".into()),
                                leaked: 3,
                            },
                        ],
                    }),
                    capsule_path: Some("target/fail.vchrono".into()),
                    suggested_pin: Some("// regression pin for prop_fail\n@test_case(1, 2)".into()),
                },
                AnvilTestReport {
                    name: "sim_ok".into(),
                    mode: TestMode::SimPulse,
                    status: VerdictStatus::Pass,
                    cached: false,
                    duration_us: 99,
                    message: None,
                    ledger: None,
                    capsule_path: None,
                    suggested_pin: Some("".into()),
                },
                AnvilTestReport {
                    name: "budget_unsup".into(),
                    mode: TestMode::BudgetGate,
                    status: VerdictStatus::Unsupported,
                    cached: false,
                    duration_us: 5,
                    message: Some("no PMU".into()),
                    ledger: None,
                    capsule_path: None,
                    suggested_pin: None,
                },
                AnvilTestReport {
                    name: "neg_ok".into(),
                    mode: TestMode::ExpectError,
                    status: VerdictStatus::Pass,
                    cached: true,
                    duration_us: 0,
                    message: None,
                    ledger: None,
                    capsule_path: None,
                    suggested_pin: None,
                },
            ],
            mutation: Some(MutantReport {
                outcomes: vec![
                    mk_outcome(1, MutantStatus::Killed),
                    mk_outcome(2, MutantStatus::Timeout),
                    mk_outcome(3, MutantStatus::Survived),
                    mk_outcome(4, MutantStatus::IllTyped),
                ],
            }),
            total_duration_us: 1338,
        },
        AnvilSuiteReport {
            tests: vec![],
            mutation: Some(MutantReport {
                outcomes: vec![mk_outcome(1, MutantStatus::IllTyped)],
            }),
            total_duration_us: 0,
        },
    ];

    let r = optimized();
    for (idx, suite) in cases.iter().enumerate() {
        let rust_text = suite.format_human();
        let input = encode_suite(suite);
        let vesper_text = decode_text(&r.anvil_suite_human.words(&input));
        assert_eq!(vesper_text, rust_text, "suite case {idx} diverged");
    }
}

#[test]
fn verdict_cache_key_hex_matches_rust() {
    use vesper_test::VerdictKey;

    fn decode_text(words: &[u64]) -> String {
        assert_eq!(words[0], 0, "expected STATUS_OK");
        let len = words[1] as usize;
        let nwords = len.div_ceil(8);
        let mut bytes = Vec::with_capacity(nwords * 8);
        for &w in &words[2..2 + nwords] {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        bytes.truncate(len);
        String::from_utf8(bytes).unwrap()
    }

    let cases = [
        VerdictKey::new("", 0, ""),
        VerdictKey::new("abc123", 42, "x86_64"),
        VerdictKey::new("deadbeef", u64::MAX, "aarch64-apple-darwin"),
        VerdictKey {
            fn_blake3: "0123456789abcdef".into(),
            sim_seed: 999_999_999,
            target_isa: "wasm32-wasip2".into(),
            harness_version: 7,
        },
    ];

    let r = optimized();
    for (idx, key) in cases.iter().enumerate() {
        let rust_hex = key.cache_key_hex();
        let mut w = words::Words::default();
        w.text(&key.fn_blake3);
        w.word(key.sim_seed);
        w.text(&key.target_isa);
        w.word(u64::from(key.harness_version));
        let vesper_hex = decode_text(&r.verdict_cache_key_hex.words(&w.finish()));
        assert_eq!(vesper_hex, rust_hex, "verdict key case {idx} diverged");
    }
}
