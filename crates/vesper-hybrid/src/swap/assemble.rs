// The package assembly of the Vesper driver's package load (#1986): the
// driver reads the graph itself (packages/vesper-driver-front/src/load.ves, slice 2, the
// `load` swap) or the Rust loader reads it (`packages::read_for_target`),
// the driver assembles it with `@vesper/check-names-packages`
// (packages/vesper-driver-front/src/assemble.ves, which documents the stream), and this
// file reads the result back into `packages::Assembled`.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use vesper::ast::{Diagnostic, Effects, Item, Module, Span, SugarEffectRegion, SugarPass};
use vesper::packages::{
    Assembled, Loading, PackageDiagnostic, PackageFileId, PackageObject, PackageVsys, SourceFile,
    SourceMap, SourceView, VSYS_TARGETS,
};

// The `ast` section reader of the parse swap.
use super::parse::parse_words;

use super::{Registry, Swap, env_off, on, open, stats};

/// The layout version this reader understands (`assembled_format()` in
/// packages/vesper-driver-front/src/assemble.ves).
const FORMAT: u64 = 2;

/// Package graphs the Vesper driver assembled.
static ASSEMBLED: AtomicU64 = AtomicU64::new(0);
/// Package graphs the Rust loader assembled because the Vesper assembler
/// does not cover them (manifest errors, oversized sources).
static FALLBACKS: AtomicU64 = AtomicU64::new(0);
/// Package graphs the Vesper driver read without their parses whose
/// modules had parse diagnostics, or carry a Vesper-lowered generator the
/// Rust checker cannot take: the Rust loader loaded them again.
static PARSE_FALLBACKS: AtomicU64 = AtomicU64::new(0);
/// The assembly's costs: Vesper is the driver's assembly, decode this
/// file's read-back.
static COST: stats::Cost = stats::Cost::new("assemble");

/// The Rust parts of the driver's package loads (`LoadPackage` and
/// `hd_assembled`), with stats on; with the assembly's Vesper time, the
/// whole load: what the ABBA timing compares with the
/// Vesper assembly on and off (tests/driver_packages.rs).
static LOAD: AtomicU64 = AtomicU64::new(0);

/// Times one part of a package load into [`LOAD`] (only with stats on).
pub(crate) struct LoadTimer(stats::Timer);

/// Starts timing a part of the driver's package load.
pub(crate) fn driver_load_timer() -> LoadTimer {
    LoadTimer(stats::Timer::start())
}

impl LoadTimer {
    pub(crate) fn stop(self) {
        self.0.lap(&LOAD);
    }
}

thread_local! {
    /// When the Vesper driver started its assembly, with stats on.
    static START: std::cell::Cell<Option<std::time::Instant>> =
        const { std::cell::Cell::new(None) };
}

/// Whether the Vesper driver assembles the package it loads: the assemble
/// swap is on (`VESPER_HYBRID_SWAPS`, and not `VESPER_HYBRID_ASSEMBLE=0`)
/// and the load leaves out test-only declarations (the assembler parses
/// every module with the ordinary parser). The Rust loader then reads the
/// graph without parsing it (`packages::read_for_target`).
pub(crate) fn driver_assembles(include_tests: bool) -> bool {
    on("assemble") && !env_off("VESPER_HYBRID_ASSEMBLE") && !include_tests
}

/// The input of the Vesper driver's assembly for `loading`, when the
/// Vesper assembler covers the graph; `None` loads it again in Rust.
/// Starts the clock of the assembly's Vesper time when stats are on.
pub(crate) fn driver_assembly_input(loading: &Loading<'_>) -> Option<Vec<u8>> {
    let input = loading.assembly_input();
    if input.is_none() {
        FALLBACKS.fetch_add(1, Relaxed);
    } else if stats::level() > 0 {
        START.with(|t| t.set(Some(std::time::Instant::now())));
    }
    input
}

/// The word cursor.
struct Words<'a> {
    w: &'a [u64],
    at: usize,
}

impl Words<'_> {
    fn next(&mut self) -> u64 {
        let v = self.w[self.at];
        self.at += 1;
        v
    }
    fn count(&mut self) -> usize {
        self.next() as usize
    }
    fn span(&mut self) -> Span {
        let start = self.count();
        start..self.count()
    }
    /// A text: its byte length, then its bytes eight per word.
    fn text(&mut self) -> String {
        let len = self.count();
        let words = &self.w[self.at..self.at + len.div_ceil(8)];
        self.at += words.len();
        let mut out = Vec::with_capacity(words.len() * 8);
        for w in words {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.truncate(len);
        String::from_utf8(out).expect("vesper-hybrid: assembled text is UTF-8")
    }
}

/// The graph of `loading`, as the Vesper driver assembled it into `words`
/// (`assembled_words` of packages/vesper-driver-front/src/assemble.ves): its modules
/// joined in load order like `Loader::assemble`'s, with the qualified
/// names and the assembler's diagnostics. A graph with parse diagnostics
/// is `rust`'s, the Rust loader's load, which reports them. A malformed
/// stream is a bug in the Vesper module, so it panics. At
/// `VESPER_HYBRID_STATS=time`, `rust` also runs to compare.
pub(crate) fn driver_assembled(
    loading: Loading<'_>,
    words: &[u64],
    rust: impl FnOnce() -> Result<Assembled, String>,
) -> Result<Assembled, String> {
    assembled_from(
        words,
        |module, qualified, diagnostics| loading.assembled(module, qualified, diagnostics),
        false,
        rust,
    )
}

/// The graph the Vesper driver read itself (`DriverGraph`), as it
/// assembled it into `words`: as [`driver_assembled`], and at
/// `VESPER_HYBRID_STATS=time` the comparison with the Rust loader's load
/// covers the whole [`Assembled`] (sources, `.vsys` libraries, objects).
pub(crate) fn driver_graph_assembled(
    graph: DriverGraph,
    words: &[u64],
    rust: impl FnOnce() -> Result<Assembled, String>,
) -> Result<Assembled, String> {
    assembled_from(
        words,
        |module, qualified, diagnostics| graph.finish(module, qualified, diagnostics),
        true,
        rust,
    )
}

fn assembled_from(
    words: &[u64],
    finish: impl FnOnce(Module, BTreeMap<String, String>, Vec<PackageDiagnostic>) -> Assembled,
    whole: bool,
    rust: impl FnOnce() -> Result<Assembled, String>,
) -> Result<Assembled, String> {
    if let Some(start) = START.with(|t| t.take()) {
        COST.vesper
            .fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
    }
    let mut r = Words { w: words, at: 0 };
    assert_eq!(r.next(), FORMAT, "vesper-hybrid: assembled_words format");
    if r.next() != 0 {
        assert_eq!(r.at, words.len(), "vesper-hybrid: trailing assembled words");
        PARSE_FALLBACKS.fetch_add(1, Relaxed);
        return rust();
    }
    ASSEMBLED.fetch_add(1, Relaxed);
    let timer = stats::Timer::start();
    let mut module = Module::default();
    for _ in 0..r.count() {
        let _file = r.next();
        let m = parse_words::read_ast_section(words, &mut r.at).module;
        module.items.extend(m.items);
        module.trait_bounds.extend(m.trait_bounds);
        module.model_uses.extend(m.model_uses);
    }
    for _ in 0..r.count() {
        module.sugar_origins.push(sugar_region(words, &mut r));
    }
    module.public_items = (0..r.count()).map(|_| r.text()).collect();
    let mut qualified = BTreeMap::new();
    for _ in 0..r.count() {
        let internal = r.text();
        qualified.insert(internal, r.text());
    }
    let n = r.count();
    let mut diagnostics = Vec::with_capacity(n);
    for _ in 0..n {
        let file = r.count();
        let code = format!("E{:04}", r.next());
        let start = r.count();
        let end = r.count();
        let mut d = Diagnostic::new(&code, r.text(), start..end);
        if r.next() == 1 {
            d = d.with_help(r.text());
        }
        diagnostics.push(PackageDiagnostic {
            file: Some(file),
            diagnostic: d,
        });
    }
    assert_eq!(r.at, words.len(), "vesper-hybrid: trailing assembled words");
    // Only the Vesper checker finishes a generator the Vesper lowering left
    // as a shell (a `gen fn` in a test block under `--include-tests`); the
    // Rust checker needs Rust's own load.
    if parse_words::uses_vesper_generator_lowering(&module) {
        // The Rust loader answers this load, so it is not one the Vesper
        // assembly answered: take it back out of that count.
        ASSEMBLED.fetch_sub(1, Relaxed);
        PARSE_FALLBACKS.fetch_add(1, Relaxed);
        return rust();
    }
    let assembled = finish(module, qualified, diagnostics);
    timer.lap(&COST.decode);
    COST.call(false, rust, |rust| {
        rust.as_ref().is_ok_and(|rust| {
            rust.module == assembled.module
                && rust.sources.qualified == assembled.sources.qualified
                && format!("{:?}", rust.diagnostics) == format!("{:?}", assembled.diagnostics)
                && (!whole || same_graph(rust, &assembled))
        })
    });
    Ok(assembled)
}

/// The passes of a sugar place in the `sugar` section (the expander's
/// `expand_words` numbering, which packages/vesper-driver-front/src/assemble.ves passes
/// through); any other word is `Sink`.
const PASS_IN: u64 = 1;
const PASS_INOUT: u64 = 2;
const PASS_OUT: u64 = 3;
/// A region without an `emits` row (else the row's `ast` section follows).
const NO_ROW: u64 = 0;

/// The pass of a sugar place.
fn sugar_pass(word: u64) -> SugarPass {
    match word {
        PASS_IN => SugarPass::In,
        PASS_INOUT => SugarPass::Inout,
        PASS_OUT => SugarPass::Out,
        _ => SugarPass::Sink,
    }
}

/// One expanded sugar region of the assembled module, its spans already
/// in the joined sources and its `emits` row renamed where the sugar is
/// defined (the `sugar` section of packages/vesper-driver-front/src/assemble.ves).
fn sugar_region(words: &[u64], r: &mut Words<'_>) -> SugarEffectRegion {
    let expanded = r.span();
    let holes = (0..r.count()).map(|_| r.span()).collect();
    let places = (0..r.count())
        .map(|_| {
            let span = r.span();
            (span, sugar_pass(r.next()))
        })
        .collect();
    let emits = if r.next() == NO_ROW {
        Effects::default()
    } else {
        match parse_words::read_ast_section(words, &mut r.at)
            .module
            .items
            .into_iter()
            .next()
        {
            Some(Item::Function(f)) => f.effects,
            _ => panic!("vesper-hybrid: an assembled sugar row is no function"),
        }
    };
    let call = r.span();
    let rule = r.span();
    SugarEffectRegion {
        expanded,
        holes,
        places,
        emits,
        call,
        rule,
    }
}

/// Lexical path normalization so relative `..` hops collapsed on Windows
/// match uncollapsed `PathBuf`s from `packages::load_for_target`.
fn norm_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

fn same_objects(a: &[PackageObject], b: &[PackageObject]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.package == y.package
                && x.display == y.display
                && x.files.len() == y.files.len()
                && x.files
                    .iter()
                    .zip(&y.files)
                    .all(|((tx, px), (ty, py))| tx == ty && norm_path(px) == norm_path(py))
        })
}

/// Whether two loads of one package agree on everything but the module,
/// its qualified names and its diagnostics.
fn same_graph(a: &Assembled, b: &Assembled) -> bool {
    a.sources.files == b.sources.files
        && a.manifest_errors.is_empty()
        && b.manifest_errors.is_empty()
        && a.package == b.package
        && a.root_module == b.root_module
        && a.root_package_files == b.root_package_files
        && a.vsys == b.vsys
        && same_objects(&a.objects, &b.objects)
}

/// Package graphs the Vesper driver read itself (#1986 slice 2).
static READ: AtomicU64 = AtomicU64::new(0);
/// Package graphs the Vesper driver started to read and handed back to the
/// Rust loader (a manifest or I/O error, or a graph it does not cover).
static READ_FALLBACKS: AtomicU64 = AtomicU64::new(0);

/// Whether the Vesper driver reads the package graph itself: the assemble
/// and load swaps are on (and not `VESPER_HYBRID_ASSEMBLE=0` or
/// `VESPER_HYBRID_LOAD=0`). Its read parses the root package with its test
/// blocks for `--include-tests` itself.
pub(crate) fn driver_reads() -> bool {
    on("assemble")
        && !env_off("VESPER_HYBRID_ASSEMBLE")
        && on("load")
        && !env_off("VESPER_HYBRID_LOAD")
}

/// The Vesper driver starts its read: with stats on, its Vesper time runs
/// from here to `hd_assembled`.
pub(crate) fn driver_read_begin() {
    if stats::level() > 0 {
        START.with(|t| t.set(Some(std::time::Instant::now())));
    }
}

/// The Vesper driver's read handed the graph back to the Rust loader: the
/// time it took counts as the load's Vesper time.
pub(crate) fn driver_read_fallback() {
    READ_FALLBACKS.fetch_add(1, Relaxed);
    if let Some(start) = START.with(|t| t.take()) {
        COST.vesper
            .fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
    }
}

/// The package graph the Vesper driver read (the `Graph` step, the layout
/// is in src/driver/load.rs): the assembler's input, from which the
/// sources come, and the `.vsys` libraries and objects.
pub(crate) struct DriverGraph {
    input: Vec<u8>,
    /// The original texts of the modules whose sugar the driver expanded,
    /// by file (files without a module, as `Loader::expand_sugars` adds).
    originals: Vec<(usize, String)>,
    vsys: Vec<PackageVsys>,
    objects: Vec<PackageObject>,
}

/// The byte cursor of the `Graph` stream.
struct Bytes<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    fn n(&mut self) -> Result<usize, String> {
        let w = self
            .b
            .get(self.at..self.at + 8)
            .ok_or("vesper-hybrid: short package graph")?;
        self.at += 8;
        usize::try_from(u64::from_le_bytes(w.try_into().expect("eight bytes")))
            .map_err(|_| "vesper-hybrid: package graph count".to_owned())
    }
    fn s(&mut self) -> Result<&'a str, String> {
        let len = self.n()?;
        let bytes = self
            .b
            .get(self.at..self.at + len)
            .ok_or("vesper-hybrid: short package graph text")?;
        self.at += len.next_multiple_of(8);
        std::str::from_utf8(bytes).map_err(|e| format!("vesper-hybrid: package graph text: {e}"))
    }
    fn target(&mut self) -> Result<Option<&'static str>, String> {
        let t = self.n()?;
        Ok(VSYS_TARGETS.get(t).map(|t| t.triple))
    }
}

/// The `Graph` step's stream.
pub(crate) fn driver_graph(arg: &[u8]) -> Result<DriverGraph, String> {
    let mut r = Bytes { b: arg, at: 0 };
    let len = r.n()?;
    let input = arg
        .get(8..8 + len)
        .ok_or("vesper-hybrid: short package graph input")?
        .to_vec();
    r.at = 8 + len;
    let mut vsys = vec![];
    for _ in 0..r.n()? {
        let (package, display, text) = (r.s()?, r.s()?, r.s()?);
        let mut targets = vec![];
        for _ in 0..r.n()? {
            let t = r
                .target()?
                .ok_or("vesper-hybrid: package graph .vsys target")?;
            targets.push((t, r.s()?.to_owned(), r.s()?.to_owned()));
        }
        vsys.push(PackageVsys {
            package: package.to_owned(),
            display: display.to_owned(),
            text: text.to_owned(),
            targets,
        });
    }
    let mut objects = vec![];
    for _ in 0..r.n()? {
        let (package, display) = (r.s()?, r.s()?);
        let mut files = vec![];
        for _ in 0..r.n()? {
            let t = r.target()?;
            files.push((t, PathBuf::from(r.s()?)));
        }
        objects.push(PackageObject {
            package: package.to_owned(),
            display: display.to_owned(),
            files,
        });
    }
    let mut originals = vec![];
    for _ in 0..r.n()? {
        let file = r.n()?;
        originals.push((file, r.s()?.to_owned()));
    }
    if r.at != arg.len() {
        return Err("vesper-hybrid: trailing package graph bytes".into());
    }
    READ.fetch_add(1, Relaxed);
    Ok(DriverGraph {
        input,
        originals,
        vsys,
        objects,
    })
}

impl DriverGraph {
    /// The [`Assembled`] of the graph around the assembler's results: the
    /// sources, the root package and its files come from the assembler's
    /// input (packages/vesper-check-names-packages/src/load.ves), as
    /// `Loading::finish` takes them from the loader.
    fn finish(
        self,
        mut module: Module,
        qualified: BTreeMap<String, String>,
        diagnostics: Vec<PackageDiagnostic>,
    ) -> Assembled {
        let mut r = Bytes {
            b: &self.input,
            at: 0,
        };
        let bad = "vesper-hybrid: the driver's assembler input";
        let mut packages = Vec::new();
        for _ in 0..r.n().expect(bad) {
            packages.push(r.s().expect(bad));
            for _ in 0..r.n().expect(bad) {
                r.s().expect(bad);
                r.n().expect(bad);
            }
            for _ in 0..r.n().expect(bad) {
                r.s().expect(bad);
            }
        }
        let mut files = vec![];
        for _ in 0..r.n().expect(bad) {
            let display = r.s().expect(bad).to_owned();
            let base = r.n().expect(bad);
            files.push(SourceFile {
                id: None,
                display,
                text: String::new(),
                base,
            });
        }
        let (mut root_module, mut root_package_files) = (None, vec![]);
        for _ in 0..r.n().expect(bad) {
            let p = r.n().expect(bad);
            let segments = r.n().expect(bad);
            for _ in 0..segments {
                r.s().expect(bad);
            }
            let file = r.n().expect(bad);
            // The wire format stores the display path and module depth. A root
            // module still contributes one filename (lib.ves or main.ves).
            let path = Path::new(&files[file].display);
            let root = path.ancestors().nth(segments.max(1) + 1).expect(bad);
            files[file].id = Some(PackageFileId {
                package: packages[p].to_owned(),
                relative: path.strip_prefix(root).expect(bad).to_owned(),
                view: SourceView::Module,
            });
            files[file].text = r.s().expect(bad).to_owned();
            if p == 0 {
                if segments == 0 && root_module.is_none() {
                    root_module = Some(file);
                }
                root_package_files.push(file);
            }
        }
        if !self.originals.is_empty() {
            let modules: BTreeMap<_, _> = files
                .iter()
                .filter_map(|source| Some((source.display.clone(), source.id.clone()?)))
                .collect();
            for (file, text) in self.originals {
                let source = &mut files[file];
                let mut id = modules.get(&source.display).expect(bad).clone();
                id.view = SourceView::SugarOriginal;
                source.id = Some(id);
                source.text = text;
            }
        }
        let sources = SourceMap {
            files,
            qualified,
            expansions: Default::default(),
        };
        module.source_layout = sources.layout();
        Assembled {
            module,
            sources,
            diagnostics,
            manifest_errors: vec![],
            package: packages.first().copied().unwrap_or_default().to_owned(),
            root_module,
            root_package_files,
            vsys: self.vsys,
            objects: self.objects,
        }
    }
}

/// The flip-gate rows of this file's swaps (`swaps::on`).
pub(super) const SWAPS: &[Swap] = &[
    open(
        "assemble",
        "driver package assembly; 0 diffs; no flip-gate configuration",
    ),
    open(
        "load",
        "driver package graph read (#1986 slice 2); 0 diffs; no flip-gate configuration",
    ),
];

pub(super) fn register(_r: &mut Registry) {}

pub(super) fn report() {
    eprintln!(
        "vesper-hybrid: assemble answered {} package loads from Vesper ({} assembled in Rust, \
         {} with parse errors or Vesper-lowered generators)",
        ASSEMBLED.load(Relaxed),
        FALLBACKS.load(Relaxed),
        PARSE_FALLBACKS.load(Relaxed),
    );
    eprintln!(
        "vesper-hybrid: load read {} package graphs in Vesper ({} handed back to Rust)",
        READ.load(Relaxed),
        READ_FALLBACKS.load(Relaxed),
    );
    eprintln!(
        "vesper-hybrid: assemble: package load {:.3} ms",
        (LOAD.load(Relaxed) + COST.vesper.load(Relaxed)) as f64 / 1e6
    );
    COST.report();
}
