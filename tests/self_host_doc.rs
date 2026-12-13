//! Self-hosting SH5 lane 15 (#1338), part 1: `@vesper/doc`
//! (packages/vesper-doc) against the Rust renderers of `crates/vesper-doc`.
//!
//! The tests JIT-compile the Vesper renderers from the package and install
//! them in the render table of `vesper_doc::swap`. Each test first renders
//! with Rust, then with the table, through the same public functions.
//! Both phases must return the same bytes or the same error text.
//!
//! - `repository_documents_render_identically`: every repository `.ves` file
//!   and doc fixture that `vesper::tooling::doc::document_source` accepts:
//!   `to_json`, `render_html` and `render_document_html` (the linked page)
//!   of its `Document`, and `to_json` and `render_html` of the full
//!   `vesper doc --json` report of the file, replayed in key order.
//! - fuzzed JSON values (`VESPER_DOC_FUZZ`, default 3,000): strings with
//!   escapes, markup and non-ASCII text, numbers, the overview's keys in
//!   every shape, and nesting on both sides of serde_json's reader limit.
//! - budget sweeps: every renderer at budgets around each output's length.
//! - `speed` (ignored; `VESPER_DOC_SPEED=1`): ABBA timing against Rust.
//!
//! Every phase runs inside one `#[test]`, because the table, once installed,
//! stays for the whole process.

#[path = "common/check_harness.rs"]
mod check_harness;
use check_harness::flip_gate;

use check_harness::{Package, repo};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;
use vesper::native::WordFunction;
use vesper_doc::{Document, Limits, swap};

// ------------------------------------------------------------ the port

struct Port {
    pretty: WordFunction,
    page: WordFunction,
    linked: WordFunction,
    capabilities: WordFunction,
    modes: WordFunction,
    heatmaps: WordFunction,
    footprints: WordFunction,
    package_impls: WordFunction,
    package_overview: WordFunction,
    codex_badges: WordFunction,
    layout_svg: WordFunction,
    typestate_svg: WordFunction,
}

static PORT: OnceLock<Port> = OnceLock::new();

fn port() -> &'static Port {
    PORT.get_or_init(|| {
        let package = Package::load("packages/vesper-doc");
        let compile = |name: &str| {
            WordFunction::compile(&package.world, name, true)
                .unwrap_or_else(|e| panic!("{name}: {e}"))
        };
        let format = compile("format");
        // SAFETY: `format` takes no parameters and returns a u64.
        assert_eq!(unsafe { format.call(&[]) }.unwrap(), swap::FORMAT);
        Port {
            pretty: compile("pretty_json"),
            page: compile("static_page"),
            linked: compile("linked_page"),
            capabilities: compile("capabilities"),
            modes: compile("mode_crossings"),
            heatmaps: compile("heatmaps"),
            footprints: compile("footprints"),
            package_impls: compile("package_impls"),
            package_overview: compile("package_overview"),
            codex_badges: compile("codex_badges"),
            layout_svg: compile("layout_svg"),
            typestate_svg: compile("typestate_svg"),
        }
    })
}

/// Calls an entry `fn(in Slice[u8]) -> ChunkSeq[u8]` on `input`.
fn call_bytes(f: &WordFunction, input: &[u8]) -> Vec<u8> {
    // A borrowed sequence header `{len, cap 0, data}` and the slice view
    // `{header, start, len}` over it.
    let header = [input.len() as u64, 0, input.as_ptr() as u64];
    let slice = [header.as_ptr() as u64, 0, input.len() as u64];
    // SAFETY: the entry takes one `in Slice[u8]`, passed as the address of
    // its three words, which live across the call, as do `header` and
    // `input`. It returns a live `ChunkSeq[u8]` header whose `data` holds
    // `len` bytes, which this copies and then frees.
    unsafe {
        let handle = f.call(&[slice.as_ptr() as u64]).unwrap();
        let h = handle as *const u64;
        let len = *h as usize;
        let data = *h.add(2) as *const u8;
        let out = if len == 0 {
            vec![]
        } else {
            std::slice::from_raw_parts(data, len).to_vec()
        };
        vesper::seq::native_runtime::vesper_seq_free(handle);
        out
    }
}

fn pretty_fn(request: &[u8]) -> Vec<u8> {
    call_bytes(&port().pretty, request)
}
fn page_fn(request: &[u8]) -> Vec<u8> {
    call_bytes(&port().page, request)
}
fn linked_fn(request: &[u8]) -> Vec<u8> {
    call_bytes(&port().linked, request)
}
fn capabilities_fn(request: &[u8]) -> Vec<u8> {
    call_bytes(&port().capabilities, request)
}
fn heatmaps_fn(request: &[u8]) -> Vec<u8> {
    call_bytes(&port().heatmaps, request)
}
fn footprints_fn(request: &[u8]) -> Vec<u8> {
    call_bytes(&port().footprints, request)
}
fn package_impls_fn(request: &[u8]) -> Vec<u8> {
    call_bytes(&port().package_impls, request)
}
fn package_overview_fn(request: &[u8]) -> Vec<u8> {
    call_bytes(&port().package_overview, request)
}
fn codex_badges_fn(request: &[u8]) -> Vec<u8> {
    call_bytes(&port().codex_badges, request)
}
fn layout_svg_fn(request: &[u8]) -> Vec<u8> {
    call_bytes(&port().layout_svg, request)
}
fn typestate_svg_fn(request: &[u8]) -> Vec<u8> {
    call_bytes(&port().typestate_svg, request)
}

const TABLE: swap::RenderTable = swap::RenderTable {
    pretty_json: pretty_fn,
    static_page: page_fn,
    linked_page: linked_fn,
};

// ------------------------------------------------ JSON replayed in order

/// A JSON value that serializes back to the exact text it was read from:
/// object keys keep their order, and numbers their spelling.
#[derive(Clone, Debug)]
enum J {
    Null,
    Bool(bool),
    Num(serde_json::Number),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl Serialize for J {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{SerializeMap, SerializeSeq};
        match self {
            J::Null => s.serialize_unit(),
            J::Bool(b) => s.serialize_bool(*b),
            J::Num(n) => n.serialize(s),
            J::Str(t) => s.serialize_str(t),
            J::Arr(items) => {
                let mut seq = s.serialize_seq(Some(items.len()))?;
                for i in items {
                    seq.serialize_element(i)?;
                }
                seq.end()
            }
            J::Obj(fields) => {
                let mut map = s.serialize_map(Some(fields.len()))?;
                for (k, v) in fields {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

/// Reads a JSON text (from serde_json) into a `J`, without a depth limit.
fn read_j(text: &[u8]) -> J {
    struct R<'a> {
        b: &'a [u8],
        i: usize,
    }
    impl R<'_> {
        fn ws(&mut self) {
            while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\n' | b'\r' | b'\t') {
                self.i += 1;
            }
        }
        fn string(&mut self) -> String {
            let start = self.i;
            self.i += 1;
            while self.b[self.i] != b'"' {
                if self.b[self.i] == b'\\' {
                    self.i += 1;
                }
                self.i += 1;
            }
            self.i += 1;
            serde_json::from_slice(&self.b[start..self.i]).unwrap()
        }
        fn value(&mut self) -> J {
            self.ws();
            let v = match self.b[self.i] {
                b'n' => {
                    self.i += 4;
                    J::Null
                }
                b't' => {
                    self.i += 4;
                    J::Bool(true)
                }
                b'f' => {
                    self.i += 5;
                    J::Bool(false)
                }
                b'"' => J::Str(self.string()),
                b'[' => {
                    self.i += 1;
                    let mut items = vec![];
                    self.ws();
                    if self.b[self.i] == b']' {
                        self.i += 1;
                    } else {
                        loop {
                            items.push(self.value());
                            self.ws();
                            let c = self.b[self.i];
                            self.i += 1;
                            if c == b']' {
                                break;
                            }
                        }
                    }
                    J::Arr(items)
                }
                b'{' => {
                    self.i += 1;
                    let mut fields = vec![];
                    self.ws();
                    if self.b[self.i] == b'}' {
                        self.i += 1;
                    } else {
                        loop {
                            self.ws();
                            let k = self.string();
                            self.ws();
                            self.i += 1; // ':'
                            let v = self.value();
                            fields.push((k, v));
                            self.ws();
                            let c = self.b[self.i];
                            self.i += 1;
                            if c == b'}' {
                                break;
                            }
                        }
                    }
                    J::Obj(fields)
                }
                _ => {
                    let start = self.i;
                    while self.i < self.b.len()
                        && matches!(
                            self.b[self.i],
                            b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                        )
                    {
                        self.i += 1;
                    }
                    J::Num(serde_json::from_slice(&self.b[start..self.i]).unwrap())
                }
            };
            self.ws();
            v
        }
    }
    R { b: text, i: 0 }.value()
}

// ------------------------------------------------------------- the cases

/// Repository `.ves` files and the doc fixtures, in path order: every
/// `.ves` file under the repository's source directories (hidden, `target`
/// and `bazel-*` directories skipped). Bazel's sandbox holds the root
/// package's files and @vesper/serde; Cargo sees every crate too.
fn sources() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if !(name.starts_with('.') || name == "target" || name.starts_with("bazel-")) {
                    walk(&path, out);
                }
            } else if name.ends_with(".ves") {
                out.push(path);
            }
        }
    }
    let mut files = vec![];
    for dir in ["bootstrap", "crates", "examples", "packages", "tests"] {
        walk(&repo().join(dir), &mut files);
    }
    files.sort();
    let stride: usize = std::env::var("VESPER_DOC_STRIDE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    files.into_iter().step_by(stride.max(1)).collect()
}

/// One rendered case: what Rust and then the port produced.
struct Outputs(Vec<Result<Vec<u8>, String>>);

fn document_outputs(doc: &Document, limits: Limits) -> Outputs {
    Outputs(vec![
        vesper_doc::to_json(doc, limits.max_output_bytes),
        vesper_doc::render_html(doc, limits),
        vesper_doc::render_document_html(doc, doc, limits),
    ])
}

fn value_outputs(v: &J, limits: Limits) -> Outputs {
    Outputs(vec![
        vesper_doc::to_json(v, limits.max_output_bytes),
        vesper_doc::render_html(v, limits),
    ])
}

/// Budgets around every length the outputs have, plus a few small ones.
fn budgets(o: &Outputs) -> Vec<usize> {
    let mut b = vec![1, 64, 1024];
    for bytes in o.0.iter().flatten() {
        let n = bytes.len();
        b.extend([n.saturating_sub(1), n, n + 1].iter().filter(|&&x| x > 0));
    }
    b.sort();
    b.dedup();
    b
}

fn limits_with(max: usize) -> Limits {
    Limits {
        max_output_bytes: max.min(8_388_608),
        ..Limits::default()
    }
}

struct Case {
    name: String,
    kind: CaseKind,
    limits: Limits,
    rust: Option<Outputs>,
}

enum CaseKind {
    Doc(Box<Document>),
    Value(J),
}

impl Case {
    fn render(&self) -> Outputs {
        match &self.kind {
            CaseKind::Doc(d) => document_outputs(d, self.limits),
            CaseKind::Value(v) => value_outputs(v, self.limits),
        }
    }
}

/// Frozen, single-file renderer input. Keep the Rust side independent of
/// the shipped CLI so the differential cannot compare a port with itself.
fn reference_report(path: &Path) -> Option<Vec<u8>> {
    use vesper_doc::{
        badges::{self, Badge, CertificateLink},
        capabilities::{self, Capabilities},
        footprints::{self, MayUseReport},
        heatmap::{self, Heatmaps},
        hoogle::{self, ImplMethod, SearchIndex},
        modes::ModeCrossings,
        visual::{self, Visuals},
    };

    #[derive(Serialize)]
    struct Report {
        schema_version: u32,
        status: &'static str,
        document: Document,
        search: Option<vesper_doc::SearchResults>,
        visuals: Visuals,
        badges: Vec<Badge>,
        proof_audits: Vec<String>,
        heatmaps: Heatmaps,
        may_use: MayUseReport,
        mode_crossings: ModeCrossings,
        capabilities: Capabilities,
        impl_methods: Vec<ImplMethod>,
        search_index: SearchIndex,
        certificates: Vec<CertificateLink>,
    }

    let source = std::fs::read_to_string(path).ok()?;
    let limits = Limits::default();
    let (document, analysis, _) =
        vesper::tooling::doc::document_with_analysis_and_wcsd(&source, limits, None).ok()?;
    let visuals =
        visual::visuals(&document.types, &document.graph, &document.functions, &[]).ok()?;
    let badges = badges::badges(&document, &[]).ok()?;
    let mut heatmaps = heatmap::heatmaps(&document.types, &document.functions, limits).ok()?;
    footprints::attach(&mut heatmaps, &analysis.may_use);
    let mut capabilities = capabilities::capabilities(&document.functions, Some(&analysis.may_use));
    for method in &analysis.impl_methods {
        let mut item = capabilities::item(&method.function, None);
        item.item = method.path();
        capabilities.items.push(item);
    }
    capabilities.items.sort_by(|a, b| a.item.cmp(&b.item));
    let search_index = hoogle::build_index(&document.functions, &badges, limits).ok()?;
    let report = Report {
        schema_version: 1,
        status: "valid",
        document,
        search: None,
        visuals,
        badges,
        proof_audits: Vec::new(),
        heatmaps,
        may_use: analysis.may_use,
        mode_crossings: analysis.mode_crossings,
        capabilities,
        impl_methods: analysis.impl_methods,
        search_index,
        certificates: Vec::new(),
    };
    let mut bytes = serde_json::to_vec_pretty(&report).unwrap();
    bytes.push(b'\n');
    (bytes.len() <= limits.max_output_bytes).then_some(bytes)
}

// ------------------------------------------------------------- the fuzzer

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const KEYS: &[&str] = &[
    "document",
    "functions",
    "types",
    "effects",
    "traits",
    "name",
    "declaration",
    "docs",
    "",
    "na\"me",
    "x",
];

fn fuzz_string(r: &mut Rng) -> String {
    const PIECES: &[&str] = &[
        "a", "Z", "&", "<", ">", "\"", "'", "\\", "\n", "\t", "\u{1}", "\u{1f}", "\u{7f}", "é",
        "水", "😀", "</pre>", "&amp;", " ", "/", "\u{2028}",
    ];
    let n = r.below(12);
    (0..n)
        .map(|_| PIECES[r.below(PIECES.len() as u64) as usize])
        .collect()
}

fn fuzz_value(r: &mut Rng, depth: usize, budget: &mut usize) -> J {
    if *budget == 0 {
        return J::Null;
    }
    *budget -= 1;
    let pick = if depth > 6 { r.below(5) } else { r.below(8) };
    match pick {
        0 => J::Null,
        1 => J::Bool(r.below(2) == 0),
        2 => J::Num(match r.below(3) {
            0 => serde_json::Number::from(r.next()),
            1 => serde_json::Number::from(r.next() as i64),
            _ => serde_json::Number::from_f64(f64::from_bits(r.next()) % 1e9).unwrap_or(0.into()),
        }),
        3 | 4 => J::Str(fuzz_string(r)),
        5 => J::Arr(
            (0..r.below(5))
                .map(|_| fuzz_value(r, depth + 1, budget))
                .collect(),
        ),
        _ => {
            let mut keys: Vec<&str> = KEYS.to_vec();
            let n = r.below(6) as usize;
            let mut fields = vec![];
            for _ in 0..n {
                if keys.is_empty() {
                    break;
                }
                let k = keys.remove(r.below(keys.len() as u64) as usize);
                fields.push((k.to_string(), fuzz_value(r, depth + 1, budget)));
            }
            J::Obj(fields)
        }
    }
}

/// A documented-looking value: the overview's sections, with items of
/// every shape.
fn fuzz_report(r: &mut Rng) -> J {
    let mut budget = 400;
    let mut item = |r: &mut Rng| -> J {
        let mut fields = vec![];
        match r.below(4) {
            0 => fields.push(("name".into(), J::Str(fuzz_string(r)))),
            1 => fields.push((
                "declaration".into(),
                J::Obj(vec![("name".into(), fuzz_value(r, 5, &mut budget))]),
            )),
            2 => fields.push(("name".into(), fuzz_value(r, 5, &mut budget))),
            _ => {}
        }
        if r.below(3) != 0 {
            fields.push(("docs".into(), J::Str(fuzz_string(r))));
        }
        if r.below(2) == 0 {
            fields.push(("other".into(), fuzz_value(r, 3, &mut budget)));
        }
        if r.below(10) == 0 {
            J::Str(fuzz_string(r))
        } else {
            J::Obj(fields)
        }
    };
    let mut sections = vec![];
    for key in ["functions", "types", "effects", "traits"] {
        if r.below(4) != 0 {
            let value = if r.below(8) == 0 {
                J::Str("not an array".into())
            } else {
                J::Arr((0..r.below(4)).map(|_| item(r)).collect())
            };
            sections.push((key.to_string(), value));
        }
    }
    let doc = J::Obj(sections);
    match r.below(3) {
        0 => doc,
        1 => J::Obj(vec![
            ("schema_version".into(), J::Num(1.into())),
            ("document".into(), doc),
        ]),
        _ => J::Arr(vec![doc]),
    }
}

/// `inner` wrapped in `depth` nested containers.
fn nest(inner: J, depth: usize, r: &mut Rng) -> J {
    let mut v = inner;
    for _ in 0..depth {
        v = if r.below(2) == 0 {
            J::Arr(vec![v])
        } else {
            J::Obj(vec![("functions".into(), v)])
        };
    }
    v
}

fn fuzz_cases() -> Vec<Case> {
    let n: u64 = std::env::var("VESPER_DOC_FUZZ")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3000);
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let mut cases = vec![];
    for i in 0..n {
        let v = match i % 4 {
            0 => fuzz_value(&mut r, 0, &mut 200),
            1 | 2 => fuzz_report(&mut r),
            _ => {
                // Around serde_json's reader limit (127 nested containers
                // parse): the overview appears or is left out.
                let depth = 120 + r.below(16) as usize;
                let inner = fuzz_report(&mut r);
                let wrapped = nest(inner, depth, &mut r);
                J::Obj(vec![("document".into(), wrapped)])
            }
        };
        cases.push(Case {
            name: format!("fuzz #{i}"),
            kind: CaseKind::Value(v),
            limits: Limits::default(),
            rust: None,
        });
    }
    // Exact depths at the limit, with a real overview inside.
    for depth in 124..=130 {
        let inner = J::Obj(vec![(
            "functions".into(),
            J::Arr(vec![J::Obj(vec![
                ("name".into(), J::Str("f<&>".into())),
                ("docs".into(), J::Str("d".into())),
            ])]),
        )]);
        let mut v = inner;
        for _ in 0..depth {
            v = J::Arr(vec![v]);
        }
        cases.push(Case {
            name: format!("nesting {depth}"),
            kind: CaseKind::Value(J::Obj(vec![("document".into(), J::Arr(vec![v]))])),
            limits: Limits::default(),
            rust: None,
        });
        // A top-level overview whose metadata is too deep for the reader.
        let mut deep = J::Null;
        for _ in 0..depth {
            deep = J::Arr(vec![deep]);
        }
        cases.push(Case {
            name: format!("deep sibling {depth}"),
            kind: CaseKind::Value(J::Obj(vec![
                (
                    "functions".into(),
                    J::Arr(vec![J::Obj(vec![("name".into(), J::Str("g".into()))])]),
                ),
                ("deep".into(), deep),
            ])),
            limits: Limits::default(),
            rust: None,
        });
    }
    cases
}

// --------------------------------------------------------------- the test

fn show(r: &Result<Vec<u8>, String>) -> String {
    match r {
        Ok(b) => format!("Ok({} bytes)", b.len()),
        Err(e) => format!("Err({e})"),
    }
}

fn first_byte_difference(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

#[test]
fn renderers_match_rust() {
    let limits = Limits::default();
    let mut cases = vec![];
    let mut documented = 0usize;
    let mut reports = 0usize;
    let mut linked = 0usize;
    for path in sources() {
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        let name = path.strip_prefix(repo()).unwrap().display().to_string();
        if let Ok(doc) = vesper::tooling::doc::document_source(&source, limits) {
            documented += 1;
            if !doc.intra_doc_links.references.is_empty() {
                linked += 1;
            }
            cases.push(Case {
                name: name.clone(),
                kind: CaseKind::Doc(Box::new(doc)),
                limits,
                rust: None,
            });
        }
        if let Some(report) = reference_report(&path) {
            reports += 1;
            let value = read_j(&report);
            // The replayed value serializes to the reference's exact bytes.
            assert_eq!(
                vesper_doc::to_json(&value, 4 * limits.max_output_bytes).unwrap(),
                report,
                "{name}: report replay"
            );
            cases.push(Case {
                name: format!("{name} (report)"),
                kind: CaseKind::Value(value),
                limits,
                rust: None,
            });
        }
    }
    eprintln!("{documented} documents ({linked} with intra-doc links), {reports} CLI reports");
    if std::env::var_os("VESPER_DOC_STRIDE").is_none() {
        assert!(documented > 50 && reports > 50, "corpus too small");
        assert!(linked > 0, "no document has an intra-doc link");
    }
    let corpus = cases.len();
    cases.extend(fuzz_cases());

    // Phase 1: Rust, and the budget sweeps' cases.
    let mut swept = vec![];
    for (i, c) in cases.iter_mut().enumerate() {
        let out = c.render();
        // Sweep the budgets of every 16th corpus case and every 64th
        // fuzzed one.
        if (i < corpus && i % 16 == 0) || (i >= corpus && i % 64 == 0) {
            for max in budgets(&out) {
                swept.push(Case {
                    name: format!("{} at budget {max}", c.name),
                    kind: match &c.kind {
                        CaseKind::Doc(d) => CaseKind::Doc(d.clone()),
                        CaseKind::Value(v) => CaseKind::Value(v.clone()),
                    },
                    limits: limits_with(max),
                    rust: None,
                });
            }
        }
        c.rust = Some(out);
    }
    for c in &mut swept {
        c.rust = Some(c.render());
    }
    cases.extend(swept);

    // Phase 2: the port.
    port();
    swap::install_render(TABLE).unwrap();
    let mut bad = 0;
    let mut overviews = 0;
    let mut errors = 0;
    for c in &cases {
        let vesper = c.render();
        let rust = c.rust.as_ref().unwrap();
        for (k, (r, v)) in rust.0.iter().zip(&vesper.0).enumerate() {
            if let Ok(b) = r {
                if k == 1 && b.windows(10).any(|w| w == b"<section><") {
                    overviews += 1;
                }
            } else {
                errors += 1;
            }
            if r != v {
                bad += 1;
                if bad <= 8 {
                    let at = match (r, v) {
                        (Ok(a), Ok(b)) => {
                            let at = first_byte_difference(a, b);
                            let ctx = |x: &[u8]| {
                                String::from_utf8_lossy(
                                    &x[at.saturating_sub(40)..(at + 40).min(x.len())],
                                )
                                .into_owned()
                            };
                            format!(
                                " at byte {at}:\n  rust:   {:?}\n  vesper: {:?}",
                                ctx(a),
                                ctx(b)
                            )
                        }
                        _ => String::new(),
                    };
                    eprintln!(
                        "{} renderer {k}: rust {} vesper {}{at}",
                        c.name,
                        show(r),
                        show(v)
                    );
                }
            }
        }
    }
    eprintln!(
        "{} cases ({corpus} from the repository), {overviews} pages with an overview, {errors} errors, {bad} differ",
        cases.len()
    );
    assert!(overviews > 50, "the overview never ran");
    assert!(errors > 50, "the budget sweeps never failed");
    assert_eq!(bad, 0);
}

/// ABBA timing of the renderers against Rust (`VESPER_DOC_SPEED=1`): the
/// `to_json` and `render_html` of every 4th file's CLI report. The port
/// side is what the swap runs: the compact serialization, the request and
/// the Vesper call.
#[test]
#[ignore]
fn speed() {
    if std::env::var("VESPER_DOC_SPEED").as_deref() != Ok("1") {
        return;
    }
    let limits = Limits::default();
    let mut values = vec![];
    for path in sources().into_iter().step_by(4) {
        if let Some(report) = reference_report(&path) {
            values.push(read_j(&report));
        }
    }
    let bytes: usize = values
        .iter()
        .map(|v| serde_json::to_vec(v).unwrap().len())
        .sum();
    let max = 4 * limits.max_output_bytes;
    let rust = |values: &[J]| {
        let t = Instant::now();
        for v in values {
            std::hint::black_box(vesper_doc::to_json(v, max).unwrap());
            std::hint::black_box(vesper_doc::render_html(v, limits).ok());
        }
        t.elapsed()
    };
    let vesper = |values: &[J]| {
        let t = Instant::now();
        for v in values {
            let compact = swap::compact(v, max).unwrap();
            std::hint::black_box(
                swap::decode(pretty_fn(&swap::pretty_request(&compact, max))).unwrap(),
            );
            if let Ok(compact) = swap::compact(v, limits.max_output_bytes) {
                let request = swap::pretty_request(&compact, limits.max_output_bytes);
                std::hint::black_box(swap::decode(page_fn(&request)).ok());
            }
        }
        t.elapsed()
    };
    port();
    // The flip gate (scripts/ci/flip-gate/doc.json, #2207).
    if flip_gate::on() {
        flip_gate::pairs("render", &mut || rust(&values), &mut || vesper(&values));
        return;
    }
    let (a1, b1, b2, a2) = (
        rust(&values),
        vesper(&values),
        vesper(&values),
        rust(&values),
    );
    let (a, b) = (a1 + a2, b1 + b2);
    eprintln!(
        "{} reports, {bytes} compact JSON bytes: rust {a1:?} {a2:?}, vesper {b1:?} {b2:?}: {:.2}x of Rust",
        values.len(),
        b.as_secs_f64() / a.as_secs_f64()
    );
}

#[test]
fn capabilities_match_rust() {
    use vesper_doc::capabilities::{
        Capabilities, Capability, CapabilityBadge, ItemCapabilities, PackageCapabilities,
        WcsdStackBound, capabilities, package, render,
    };

    #[derive(Serialize)]
    struct CapsInput<'a> {
        caps: &'a Capabilities,
        package: Option<&'a PackageCapabilities>,
    }

    let synth_caps = Capabilities {
        items: vec![
            ItemCapabilities {
                item: "pure_fn<T>".to_string(),
                effects: vec![],
                badges: vec![
                    CapabilityBadge {
                        capability: Capability::Pure,
                        evidence: "eff [] & \"verified\"".to_string(),
                    },
                    CapabilityBadge {
                        capability: Capability::ZeroAlloc,
                        evidence: "no Alloc".to_string(),
                    },
                ],
                undetermined: None,
                wcsd_stack: Some(WcsdStackBound {
                    target: "x86_64".to_string(),
                    worst_case_bytes: Some(128),
                    worst_path: vec!["pure_fn".to_string(), "helper<A&B>".to_string()],
                    unavailable_reason: None,
                }),
            },
            ItemCapabilities {
                item: "rt_fn".to_string(),
                effects: vec![
                    "Realtime".to_string(),
                    "ConstTime".to_string(),
                    "DetFloat".to_string(),
                ],
                badges: vec![
                    CapabilityBadge {
                        capability: Capability::UncancellableLinearIo,
                        evidence: "linear".to_string(),
                    },
                    CapabilityBadge {
                        capability: Capability::AbortableCheckpoint,
                        evidence: "tx's".to_string(),
                    },
                    CapabilityBadge {
                        capability: Capability::ConstantTime,
                        evidence: "secret-flow".to_string(),
                    },
                    CapabilityBadge {
                        capability: Capability::HardRealtime,
                        evidence: "realtime".to_string(),
                    },
                    CapabilityBadge {
                        capability: Capability::DeterministicFloat,
                        evidence: "detfloat".to_string(),
                    },
                ],
                undetermined: None,
                wcsd_stack: Some(WcsdStackBound {
                    target: "aarch64".to_string(),
                    worst_case_bytes: Some(64),
                    worst_path: vec![],
                    unavailable_reason: None,
                }),
            },
            ItemCapabilities {
                item: "open_fn".to_string(),
                effects: vec!["Fail".to_string()],
                badges: vec![],
                undetermined: Some("open row '..r'".to_string()),
                wcsd_stack: Some(WcsdStackBound {
                    target: "wasm32".to_string(),
                    worst_case_bytes: None,
                    worst_path: vec![],
                    unavailable_reason: Some("dynamic <call>".to_string()),
                }),
            },
        ],
    };

    let synth_pkg_some = PackageCapabilities {
        ceiling: Some(vec!["Realtime".to_string(), "ConstTime".to_string()]),
        effects: vec![
            "ConstTime".to_string(),
            "Fail".to_string(),
            "Realtime".to_string(),
        ],
        badges: vec![Capability::Pure, Capability::ZeroAlloc],
        outside_ceiling: vec![("open_fn".to_string(), "Fail&More".to_string())],
        undetermined: vec!["open_fn".to_string()],
    };
    let synth_pkg_none = PackageCapabilities {
        ceiling: None,
        effects: vec![],
        badges: vec![],
        outside_ceiling: vec![],
        undetermined: vec![],
    };

    let mut cases: Vec<(Capabilities, Option<PackageCapabilities>)> = vec![
        (Capabilities::default(), None),
        (synth_caps.clone(), Some(synth_pkg_some)),
        (synth_caps, Some(synth_pkg_none)),
    ];

    for path in sources() {
        let Some(report) = reference_report(&path) else {
            continue;
        };
        let value: serde_json::Value = serde_json::from_slice(&report).unwrap();
        let doc_val = value.get("document").unwrap_or(&value);
        if let Ok(doc) = serde_json::from_value::<Document>(doc_val.clone()) {
            let caps = capabilities(&doc.functions, None);
            let pkg = package(
                &caps.items,
                Some(&["Alloc".to_string(), "Fail".to_string()]),
            );
            cases.push((caps, Some(pkg)));
        }
    }

    port();
    for (idx, (caps, pkg)) in cases.iter().enumerate() {
        let rust_html = render(caps, pkg.as_ref());
        let json = serde_json::to_vec(&CapsInput {
            caps,
            package: pkg.as_ref(),
        })
        .unwrap();
        let raw = capabilities_fn(&json);
        let vesper_bytes = swap::decode(raw).unwrap_or_else(|e| panic!("case {idx}: {e}"));
        let vesper_html = String::from_utf8(vesper_bytes).unwrap();
        assert_eq!(vesper_html, rust_html, "case {idx} diverged");
    }
}

fn modes_fn(input: &[u8]) -> Vec<u8> {
    call_bytes(&port().modes, input)
}

#[test]
fn mode_crossings_match_rust() {
    use vesper_doc::Mode;
    use vesper_doc::modes::{ModeCrossing, ModeCrossings, TypeParam, render, table};

    let empty = ModeCrossings::default();
    let rich = ModeCrossings {
        tables: vec![
            table(
                "Box<T>",
                "documented",
                Mode::Affine,
                vec![TypeParam {
                    name: "T".into(),
                    bound: Mode::Affine,
                }],
                |args| args[0].max(Mode::Affine),
            ),
            table(
                "Pair",
                "builtin",
                Mode::Copy,
                vec![
                    TypeParam {
                        name: "A".into(),
                        bound: Mode::Linear,
                    },
                    TypeParam {
                        name: "B".into(),
                        bound: Mode::Linear,
                    },
                ],
                |args| args[0].max(args[1]),
            ),
            ModeCrossing {
                ty: "Big\"&<>'".into(),
                origin: "documented".into(),
                declared_mode: Mode::Linear,
                params: (0..5)
                    .map(|i| TypeParam {
                        name: format!("P{i}"),
                        bound: Mode::Linear,
                    })
                    .collect(),
                rows: table(
                    "Big",
                    "documented",
                    Mode::Linear,
                    (0..5)
                        .map(|i| TypeParam {
                            name: format!("P{i}"),
                            bound: Mode::Linear,
                        })
                        .collect(),
                    |_| Mode::Linear,
                )
                .rows,
                complete: false,
            },
        ],
        unsupported: vec![("<R>".into(), "row \"poly\"".into())],
    };

    for (label, c) in [("empty", &empty), ("rich", &rich)] {
        let rust_html = render(c);
        let json = serde_json::to_vec(c).unwrap();
        let vesper_html = String::from_utf8(swap::decode(modes_fn(&json)).unwrap()).unwrap();
        assert_eq!(vesper_html, rust_html, "mismatch for {label}");
    }
}

#[test]
fn heatmaps_match_rust() {
    use vesper_doc::Pass;
    use vesper_doc::heatmap::{Access, FootprintRow, Heatmap, Heatmaps, heatmaps, render};

    let mut cases: Vec<Heatmaps> = vec![
        Heatmaps::default(),
        Heatmaps {
            heatmaps: vec![Heatmap {
                ty: "Broker<A&B>".to_string(),
                leaves: vec![
                    "index".to_string(),
                    "metrics".to_string(),
                    "tag's".to_string(),
                ],
                rows: vec![
                    FootprintRow {
                        function: "update<T>".to_string(),
                        parameter: "self's".to_string(),
                        pass: Pass::Inout,
                        selector: vec!["index".to_string(), "a&b".to_string()],
                        cells: vec![Access::Write, Access::Free, Access::Read],
                        free: vec!["metrics".to_string(), "tag's".to_string()],
                        may_use: Some(vec![Access::Free, Access::Free, Access::Read]),
                    },
                    FootprintRow {
                        function: "inspect".to_string(),
                        parameter: "b".to_string(),
                        pass: Pass::In,
                        selector: vec![],
                        cells: vec![Access::Read, Access::Consume, Access::Free],
                        free: vec!["tag's".to_string()],
                        may_use: Some(vec![Access::Read, Access::Free, Access::Free]),
                    },
                    FootprintRow {
                        function: "close".to_string(),
                        parameter: "b".to_string(),
                        pass: Pass::Sink,
                        selector: vec![],
                        cells: vec![Access::Consume, Access::Free, Access::Write],
                        free: vec![],
                        may_use: None,
                    },
                ],
                writers: vec![1, 0, 1],
                readers: vec![1, 0, 1],
                consumers: vec![1, 1, 0],
                opaque: vec![("tag's".to_string(), "enum <T> & \"more\"".to_string())],
            }],
            unsupported: vec![("Pair<A>".to_string(), "generic & 'opaque'".to_string())],
        },
    ];

    for path in sources() {
        let Some(report) = reference_report(&path) else {
            continue;
        };
        let value: serde_json::Value = serde_json::from_slice(&report).unwrap();
        let doc_val = value.get("document").unwrap_or(&value);
        if let Ok(doc) = serde_json::from_value::<Document>(doc_val.clone())
            && let Ok(maps) = heatmaps(&doc.types, &doc.functions, Limits::default())
        {
            cases.push(maps);
        }
    }

    port();
    for (idx, maps) in cases.iter().enumerate() {
        let rust_html = render(maps);
        let json = serde_json::to_vec(maps).unwrap();
        let raw = heatmaps_fn(&json);
        let vesper_bytes = swap::decode(raw).unwrap_or_else(|e| panic!("case {idx}: {e}"));
        let vesper_html = String::from_utf8(vesper_bytes).unwrap();
        assert_eq!(vesper_html, rust_html, "case {idx} diverged");
    }
}

#[test]
fn footprints_match_rust() {
    use vesper_doc::Pass;
    use vesper_doc::footprints::{FunctionMayUse, MayUseReport, ParamMayUse, PathUse, render};
    use vesper_doc::heatmap::Access;

    let mut cases: Vec<MayUseReport> = vec![
        MayUseReport::default(),
        MayUseReport {
            functions: vec![
                FunctionMayUse {
                    function: "transfer<T&U>".to_string(),
                    parameters: vec![
                        ParamMayUse {
                            parameter: "src's".to_string(),
                            pass: Pass::Inout,
                            declared: vec!["balance".to_string(), "tag".to_string()],
                            uses: vec![
                                PathUse {
                                    path: "".to_string(),
                                    access: Access::Read,
                                },
                                PathUse {
                                    path: "balance.cents".to_string(),
                                    access: Access::Write,
                                },
                            ],
                            unused_declared: vec!["tag&meta".to_string()],
                        },
                        ParamMayUse {
                            parameter: "unused_p".to_string(),
                            pass: Pass::In,
                            declared: vec![],
                            uses: vec![],
                            unused_declared: vec![],
                        },
                        ParamMayUse {
                            parameter: "sink_p".to_string(),
                            pass: Pass::Sink,
                            declared: vec![],
                            uses: vec![PathUse {
                                path: "".to_string(),
                                access: Access::Consume,
                            }],
                            unused_declared: vec![],
                        },
                    ],
                    performed_effects: vec!["Fail".to_string(), "Log<A>".to_string()],
                    effects_complete: false,
                    declared_unperformed: vec!["Alloc".to_string(), "Net&Io".to_string()],
                },
                FunctionMayUse {
                    function: "pure_helper".to_string(),
                    parameters: vec![],
                    performed_effects: vec![],
                    effects_complete: true,
                    declared_unperformed: vec![],
                },
            ],
            unsupported: vec![(
                "bad<fn>".to_string(),
                "depth \"exceeded\" & 'more'".to_string(),
            )],
        },
    ];

    let fixture = repo().join("crates/vesper-doc/tests/fixtures/account-footprints.json");
    if let Ok(bytes) = std::fs::read(&fixture)
        && let Ok(report) = serde_json::from_slice::<MayUseReport>(&bytes)
    {
        cases.push(report);
    }

    port();
    for (idx, report) in cases.iter().enumerate() {
        let rust_html = render(report);
        let json = serde_json::to_vec(report).unwrap();
        let raw = footprints_fn(&json);
        let vesper_bytes = swap::decode(raw).unwrap_or_else(|e| panic!("case {idx}: {e}"));
        let vesper_html = String::from_utf8(vesper_bytes).unwrap();
        assert_eq!(vesper_html, rust_html, "case {idx} diverged");
    }
}

#[test]
fn package_pages_match_rust() {
    use vesper_doc::capabilities::{Capability, PackageCapabilities};
    use vesper_doc::hoogle::ImplMethod;
    use vesper_doc::package::{FileSummary, render_impls, render_overview};
    use vesper_doc::{Effects, FunctionDoc, Mode, Span, Type};

    fn dummy_fn(name: &str) -> FunctionDoc {
        FunctionDoc {
            name: name.to_string(),
            docs: String::new(),
            span: Span { start: 0, end: 0 },
            generics: vec![],
            parameters: vec![],
            result: Type::unit(),
            declared_result: Type::unit(),
            result_mode: Mode::Copy,
            effects: Effects {
                instances: vec![],
                tail: None,
            },
            effect_resumptions: vec![],
            unsupported: vec![],
        }
    }

    let impl_cases: Vec<Vec<ImplMethod>> = vec![
        vec![],
        vec![
            ImplMethod {
                conformance: "pkg::Point_Score".to_string(),
                trait_name: "Score".to_string(),
                trait_args: vec![],
                method: "score".to_string(),
                self_ty: "Point<A&B>".to_string(),
                model: None,
                public: true,
                function: dummy_fn("score"),
            },
            ImplMethod {
                conformance: "pkg::X_Convert".to_string(),
                trait_name: "Convert".to_string(),
                trait_args: vec!["i64".to_string(), "Str's".to_string()],
                method: "convert".to_string(),
                self_ty: "X".to_string(),
                model: None,
                public: false,
                function: dummy_fn("convert"),
            },
            ImplMethod {
                conformance: "pkg::ByX".to_string(),
                trait_name: "Score".to_string(),
                trait_args: vec![],
                method: "score".to_string(),
                self_ty: "X".to_string(),
                model: Some("ByX\"&<>'".to_string()),
                public: false,
                function: dummy_fn("score"),
            },
        ],
    ];

    port();
    for (idx, impls) in impl_cases.iter().enumerate() {
        let rust_html = render_impls(impls);
        let json = serde_json::to_vec(impls).unwrap();
        let raw = package_impls_fn(&json);
        let vesper_bytes = swap::decode(raw).unwrap_or_else(|e| panic!("impl case {idx}: {e}"));
        let vesper_html = String::from_utf8(vesper_bytes).unwrap();
        assert_eq!(vesper_html, rust_html, "impl case {idx} diverged");
    }

    #[derive(Serialize)]
    struct OverviewInput<'a> {
        name: &'a str,
        files: &'a [FileSummary],
        caps: &'a PackageCapabilities,
        search_href: &'a str,
    }

    let overview_cases: Vec<(&str, Vec<FileSummary>, PackageCapabilities, &str)> = vec![
        (
            "empty_pkg",
            vec![],
            PackageCapabilities::default(),
            "search.html",
        ),
        (
            "@vesper/doc <core>",
            vec![
                FileSummary {
                    file: "src/lib.ves".to_string(),
                    href: "lib.html?a=1&b=2".to_string(),
                    module_docs: "".to_string(),
                    functions: 3,
                    types: 1,
                    impl_methods: 0,
                },
                FileSummary {
                    file: "src/mode's.ves".to_string(),
                    href: "modes.html".to_string(),
                    module_docs: "First \"line\" & more\nSecond line\nThird".to_string(),
                    functions: 10,
                    types: 2,
                    impl_methods: 4,
                },
                FileSummary {
                    file: "src/crlf.ves".to_string(),
                    href: "crlf.html".to_string(),
                    module_docs: "CRLF <line>\r\nIgnored second".to_string(),
                    functions: 0,
                    types: 0,
                    impl_methods: 1,
                },
            ],
            PackageCapabilities {
                ceiling: Some(vec!["Fail".to_string(), "Alloc".to_string()]),
                effects: vec!["Fail".to_string(), "Net".to_string()],
                badges: vec![Capability::ZeroAlloc, Capability::Pure],
                outside_ceiling: vec![("open_fn".to_string(), "Net&Io".to_string())],
                undetermined: vec!["open_fn".to_string()],
            },
            "pkg/search.html?q=a&b=c",
        ),
    ];

    for (idx, (name, files, caps, search_href)) in overview_cases.iter().enumerate() {
        let rust_html = render_overview(name, files, caps, search_href);
        let json = serde_json::to_vec(&OverviewInput {
            name,
            files,
            caps,
            search_href,
        })
        .unwrap();
        let raw = package_overview_fn(&json);
        let vesper_bytes = swap::decode(raw).unwrap_or_else(|e| panic!("overview case {idx}: {e}"));
        let vesper_html = String::from_utf8(vesper_bytes).unwrap();
        assert_eq!(vesper_html, rust_html, "overview case {idx} diverged");
    }
}

#[test]
fn codex_badges_match_rust() {
    use vesper_doc::badges::{Badge, BadgeLevel, CertificateLink, CertificateStatus, Evidence};
    use vesper_doc::visual::{Visuals, render_codex_html};

    fn extract_badges_section(html: &str) -> &str {
        let start = html.find("<section id=\"codex-badges\">").unwrap();
        let rest = &html[start..];
        let end = rest.find("</section>").unwrap() + "</section>".len();
        &rest[..end]
    }

    let doc: Document = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "source_bytes": 0,
        "module_docs": "",
        "doc_comments": [],
        "functions": [],
        "types": [],
        "effects": [],
        "traits": [],
        "conformances": [],
        "source_conformances": [],
        "graph": {"states": [], "edges": [], "omitted": []},
        "reachability": [],
        "limitations": []
    }))
    .unwrap();
    let visuals = Visuals::default();

    let base_badges = vec![
        Badge {
            item: "verify<T>".to_string(),
            kind: "function".to_string(),
            anchors: vec!["Thm.a".to_string()],
            level: BadgeLevel::Proved,
            reason: "proved & verified".to_string(),
            evidence: vec![
                Evidence {
                    theorem: "Thm.a".to_string(),
                    axioms: vec!["propext".to_string(), "quot".to_string()],
                    module: "Mod.A".to_string(),
                    lean_version: "4.12.0".to_string(),
                    artifact_inventory_blake3: "0123456789abcdef0123456789abcdef".to_string(),
                    auditor_blake3: "aaaa".to_string(),
                },
                Evidence {
                    theorem: "Thm.b<X>".to_string(),
                    axioms: vec![],
                    module: "Mod.B".to_string(),
                    lean_version: "4.12.0".to_string(),
                    artifact_inventory_blake3: "short".to_string(),
                    auditor_blake3: "bbbb".to_string(),
                },
            ],
            certificates: vec![],
        },
        Badge {
            item: "State's".to_string(),
            kind: "type".to_string(),
            anchors: vec!["Inv.one".to_string(), "Inv.two".to_string()],
            level: BadgeLevel::Audited,
            reason: "allowed \"axiom\"".to_string(),
            evidence: vec![],
            certificates: vec![],
        },
        Badge {
            item: "unverified_fn".to_string(),
            kind: "function".to_string(),
            anchors: vec![],
            level: BadgeLevel::Unverified,
            reason: "missing <audit>".to_string(),
            evidence: vec![],
            certificates: vec![],
        },
    ];

    let mut with_certs = base_badges.clone();
    with_certs[0].certificates = vec![
        CertificateLink {
            module: "Mod.A".to_string(),
            artifact_inventory_blake3: "0123456789abcdef".to_string(),
            path: "a/b.olean".to_string(),
            bytes: 123,
            blake3: "fedcba9876543210deadbeef".to_string(),
            status: CertificateStatus::Linked,
            object_id: Some("artifact:blob:1".to_string()),
            href: Some("certs/a.olean?x=1&y=2".to_string()),
        },
        CertificateLink {
            module: "Mod.B".to_string(),
            artifact_inventory_blake3: "0123456789abcdef".to_string(),
            path: "b/c.olean".to_string(),
            bytes: 45,
            blake3: "1234".to_string(),
            status: CertificateStatus::Linked,
            object_id: Some("artifact:blob:2<x>".to_string()),
            href: None,
        },
        CertificateLink {
            module: "Mod.C".to_string(),
            artifact_inventory_blake3: "0123456789abcdef".to_string(),
            path: "c/d.olean".to_string(),
            bytes: 0,
            blake3: "".to_string(),
            status: CertificateStatus::Missing,
            object_id: None,
            href: None,
        },
    ];

    let cases: Vec<Vec<Badge>> = vec![vec![], base_badges, with_certs];

    port();
    for (idx, badges) in cases.iter().enumerate() {
        let full_bytes =
            render_codex_html(&doc, &doc, &visuals, badges, 1, Limits::default()).unwrap();
        let full_html = String::from_utf8(full_bytes).unwrap();
        let rust_section = extract_badges_section(&full_html);

        let json = serde_json::to_vec(badges).unwrap();
        let raw = codex_badges_fn(&json);
        let vesper_bytes = swap::decode(raw).unwrap_or_else(|e| panic!("case {idx}: {e}"));
        let vesper_section = String::from_utf8(vesper_bytes).unwrap();
        assert_eq!(vesper_section, rust_section, "case {idx} diverged");
    }
}

#[derive(Serialize)]
struct LayoutSvgRequest<'a> {
    diagram: &'a vesper_doc::visual::LayoutDiagram,
    symbols: &'a vesper_doc::visual::Symbols,
}

#[test]
fn layout_svg_matches_rust() {
    use vesper_doc::visual::{
        CACHE_LINE_BYTES, ENDIAN_BIG, ENDIAN_LITTLE, ENDIAN_NATIVE, ENDIAN_ZERO_PAD, LayoutDiagram,
        LayoutSource, Symbols, WireFieldSpan, layout_svg,
    };

    let mut syms = Symbols::default();
    let s_hdr = syms.intern("hdr<v1>").unwrap();
    let s_payload = syms.intern("payload_data_long_name").unwrap();
    let s_pad = syms.intern("pad").unwrap();
    let s_uni = syms.intern("αβγδεζηθ").unwrap();
    let s_zero = syms.intern("zero_width_marker").unwrap();

    let diagrams = [
        LayoutDiagram {
            name: "Empty".into(),
            source: LayoutSource::Native,
            bytes: 0,
            alignment: 8,
            spans: vec![],
        },
        LayoutDiagram {
            name: "Packet<\"Wire\">".into(),
            source: LayoutSource::Wire,
            bytes: 128,
            alignment: 1,
            spans: vec![
                WireFieldSpan {
                    byte_offset: 0,
                    byte_width: 4,
                    cache_line_idx: 0,
                    endian_tag: ENDIAN_NATIVE,
                    is_hot_tile_col: 0,
                    field_sym_id: s_hdr,
                },
                WireFieldSpan {
                    byte_offset: 4,
                    byte_width: 4,
                    cache_line_idx: 0,
                    endian_tag: ENDIAN_LITTLE,
                    is_hot_tile_col: 0,
                    field_sym_id: s_zero,
                },
                WireFieldSpan {
                    byte_offset: 8,
                    byte_width: 0,
                    cache_line_idx: 0,
                    endian_tag: ENDIAN_ZERO_PAD,
                    is_hot_tile_col: 0,
                    field_sym_id: s_pad,
                },
                WireFieldSpan {
                    byte_offset: 56,
                    byte_width: 24,
                    cache_line_idx: 0,
                    endian_tag: ENDIAN_BIG,
                    is_hot_tile_col: 0,
                    field_sym_id: s_payload,
                },
                WireFieldSpan {
                    byte_offset: 80,
                    byte_width: 3,
                    cache_line_idx: 1,
                    endian_tag: ENDIAN_LITTLE,
                    is_hot_tile_col: 0,
                    field_sym_id: s_uni,
                },
                WireFieldSpan {
                    byte_offset: 83,
                    byte_width: 2,
                    cache_line_idx: 1,
                    endian_tag: ENDIAN_ZERO_PAD,
                    is_hot_tile_col: 0,
                    field_sym_id: 999,
                },
            ],
        },
        // Error: exceeds 64 cache lines
        LayoutDiagram {
            name: "TooBig<1>".into(),
            source: LayoutSource::Native,
            bytes: CACHE_LINE_BYTES * 64 + 1,
            alignment: 8,
            spans: vec![],
        },
        // Error: field exceeds layout
        LayoutDiagram {
            name: "Overflow".into(),
            source: LayoutSource::Wire,
            bytes: 16,
            alignment: 1,
            spans: vec![WireFieldSpan {
                byte_offset: 8,
                byte_width: 12,
                cache_line_idx: 0,
                endian_tag: ENDIAN_BIG,
                is_hot_tile_col: 0,
                field_sym_id: s_hdr,
            }],
        },
        // Error: span u32 overflow
        LayoutDiagram {
            name: "U32Wrap".into(),
            source: LayoutSource::Wire,
            bytes: 16,
            alignment: 1,
            spans: vec![WireFieldSpan {
                byte_offset: u32::MAX - 2,
                byte_width: 8,
                cache_line_idx: 0,
                endian_tag: ENDIAN_NATIVE,
                is_hot_tile_col: 0,
                field_sym_id: s_hdr,
            }],
        },
    ];

    port();
    for (idx, diagram) in diagrams.iter().enumerate() {
        let rust_res = layout_svg(diagram, &syms);
        let req = LayoutSvgRequest {
            diagram,
            symbols: &syms,
        };
        let json = serde_json::to_vec(&req).unwrap();
        let raw = layout_svg_fn(&json);
        let vesper_res = swap::decode(raw).map(|b| String::from_utf8(b).unwrap());
        assert_eq!(vesper_res, rust_res, "layout_svg case {idx} diverged");
    }
}

#[test]
fn typestate_svg_matches_rust() {
    use vesper_doc::visual::{
        LinearEdge, PASS_INOUT_STEP, PASS_SINK_STEP, PASS_TERMINAL_SINK, Symbols, Visuals,
        typestate_svg,
    };

    let mut syms = Symbols::default();
    let s_open = syms.intern("Open").unwrap();
    let s_ready = syms.intern("Ready<T>").unwrap();
    let s_stalled = syms.intern("Stalled").unwrap();
    let m_write = syms.intern("write").unwrap();
    let m_commit = syms.intern("commit&flush").unwrap();
    let m_upgrade = syms.intern("upgrade").unwrap();

    let visuals_cases = [
        Visuals::default(),
        Visuals {
            symbols: syms.clone(),
            layouts: vec![],
            unsupported_layouts: vec![],
            typestate_edges: vec![
                LinearEdge {
                    from_typestate_sym: s_open,
                    method_sym: m_write,
                    pass_mode_tag: PASS_INOUT_STEP,
                    to_typestate_opt: s_ready,
                    resumption_is_linear: false,
                },
                LinearEdge {
                    from_typestate_sym: s_ready,
                    method_sym: m_upgrade,
                    pass_mode_tag: PASS_SINK_STEP,
                    to_typestate_opt: s_open,
                    resumption_is_linear: true,
                },
                LinearEdge {
                    from_typestate_sym: s_ready,
                    method_sym: m_commit,
                    pass_mode_tag: PASS_TERMINAL_SINK,
                    to_typestate_opt: 0,
                    resumption_is_linear: false,
                },
                LinearEdge {
                    from_typestate_sym: s_open,
                    method_sym: 999,
                    pass_mode_tag: PASS_TERMINAL_SINK,
                    to_typestate_opt: 0,
                    resumption_is_linear: true,
                },
            ],
            typestates: vec![s_open, s_ready, s_stalled],
            typestate_labels: vec!["Txn@Open".into()],
        },
        // Error: edge from unknown state
        Visuals {
            symbols: syms.clone(),
            layouts: vec![],
            unsupported_layouts: vec![],
            typestate_edges: vec![LinearEdge {
                from_typestate_sym: 999,
                method_sym: m_write,
                pass_mode_tag: PASS_INOUT_STEP,
                to_typestate_opt: 0,
                resumption_is_linear: false,
            }],
            typestates: vec![s_open],
            typestate_labels: vec![],
        },
        // Error: edge to unknown state
        Visuals {
            symbols: syms,
            layouts: vec![],
            unsupported_layouts: vec![],
            typestate_edges: vec![LinearEdge {
                from_typestate_sym: s_open,
                method_sym: m_write,
                pass_mode_tag: PASS_INOUT_STEP,
                to_typestate_opt: 888,
                resumption_is_linear: false,
            }],
            typestates: vec![s_open],
            typestate_labels: vec![],
        },
    ];

    port();
    for (idx, visuals) in visuals_cases.iter().enumerate() {
        let rust_res = typestate_svg(visuals);
        let json = serde_json::to_vec(visuals).unwrap();
        let raw = typestate_svg_fn(&json);
        let vesper_res = swap::decode(raw).map(|b| String::from_utf8(b).unwrap());
        assert_eq!(vesper_res, rust_res, "typestate_svg case {idx} diverged");
    }
}
