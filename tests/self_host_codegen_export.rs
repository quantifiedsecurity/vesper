//! Self-hosting SH4 lane 12 (#1286): `@vesper/codegen-export` against the
//! Rust export ABI in src/native_export.rs and src/native_export/**.
//!
//! Part 1 ports the Rust binding generators (`rust_binding`, ABI v1-v4).
//! The corpus is every Vesper library a port crate or the hybrid build
//! links (the `Port::new` calls of crates/*/build.rs, listed in [`PORTS`]),
//! compiled with the `vesper` executable exactly as the port harness does
//! (`build --lib`, with `--no-opt`: the binding does not depend on the
//! optimizer), plus every interface again under other binding options.
//!
//! - `rust_bindings_match_committed`: the Rust generator on each
//!   interface reproduces the crate's committed binding, which checks
//!   that [`PORTS`] builds each library as its build script does.
//! - `vesper_bindings_match_rust`: the Vesper generator's text equals the
//!   Rust generator's, byte for byte, for every interface and every
//!   options variant.
//!
//! `CODEGEN_EXPORT_PORTS` limits the corpus to a comma-separated list of
//! libraries (the default is all of them).
#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "self_host_codegen_export/plan_words.rs"]
mod plan_words;
#[path = "self_host_codegen_export/ports.rs"]
mod ports;
#[path = "self_host_codegen_export/words.rs"]
mod words;

use check_harness::*;
use ports::*;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use vesper::native::export::{BindingOptions, LibraryInterface, rust_binding};

fn package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-codegen-export"))
}

/// One compiled library.
struct Built {
    crate_dir: PathBuf,
    library: &'static str,
    rust_types: Option<&'static str>,
    binding: &'static str,
    interface: LibraryInterface,
    /// The `--interface` file as the CLI wrote it.
    json: String,
    /// The port entry, to build it again another way.
    port: &'static Port,
}

fn selected(library: &str) -> bool {
    match std::env::var("CODEGEN_EXPORT_PORTS") {
        Ok(list) if !list.is_empty() => list.split(',').any(|l| l.trim() == library),
        _ => true,
    }
}

fn build(port: &'static Port, scratch: &Path) -> Result<Built, String> {
    let (krate, library, _, rust_types, binding) = *port;
    let dir = repo().join("crates").join(krate);
    let input = port_input(port, &repo(), scratch)?;
    let json = scratch.join(format!("{library}.json"));
    let out = Command::new(env!("CARGO_BIN_EXE_vesper"))
        .args(["build", "--no-opt", "--lib", "--lib-name", library])
        .arg(&input)
        .arg("-o")
        .arg(scratch.join(format!("{library}.o")))
        .arg("--interface")
        .arg(&json)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "{library}: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let text = std::fs::read_to_string(&json).map_err(|e| e.to_string())?;
    let interface = serde_json::from_str(&text).map_err(|e| format!("{library}: {e}"))?;
    Ok(Built {
        crate_dir: dir,
        library,
        rust_types,
        binding,
        interface,
        json: text,
        port,
    })
}

/// Every selected library, compiled once per test binary (four at a time).
fn corpus() -> &'static [Built] {
    static C: OnceLock<Vec<Built>> = OnceLock::new();
    C.get_or_init(|| {
        let scratch =
            std::env::temp_dir().join(format!("vesper-codegen-export-{}", std::process::id()));
        std::fs::create_dir_all(&scratch).expect("scratch directory");
        let ports: Vec<&'static Port> = PORTS.iter().filter(|p| selected(p.1)).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let results = std::sync::Mutex::new(vec![]);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(p) = ports.get(i) else { break };
                        let r = build(p, &scratch);
                        results.lock().unwrap().push((i, r));
                    }
                });
            }
        });
        let _ = std::fs::remove_dir_all(&scratch);
        let mut results = results.into_inner().unwrap();
        results.sort_by_key(|(i, _)| *i);
        let mut out = vec![];
        for (_, r) in results {
            match r {
                Ok(b) => out.push(b),
                Err(e) => panic!("build failed: {e}"),
            }
        }
        out
    })
}

fn options(b: &Built) -> BindingOptions {
    BindingOptions {
        types_path: b.rust_types.map(str::to_string),
    }
}

/// The options a library is checked under: its own, plus no types path
/// and a made-up one (so every library exercises both generator paths).
fn variants(b: &Built) -> Vec<BindingOptions> {
    let mut v = vec![options(b)];
    for alt in [None, Some("crate::alt::types")] {
        let alt = alt.map(str::to_string);
        if alt != v[0].types_path {
            v.push(BindingOptions { types_path: alt });
        }
    }
    v
}

#[test]
fn rust_bindings_match_committed() {
    let mut stale = vec![];
    for b in corpus() {
        let committed = std::fs::read_to_string(b.crate_dir.join(b.binding))
            .unwrap_or_default()
            .replace("\r\n", "\n");
        if rust_binding(&b.interface, &options(b)) != committed {
            stale.push(b.library);
        }
    }
    eprintln!(
        "committed bindings: {} of {} reproduced",
        corpus().len() - stale.len(),
        corpus().len()
    );
    assert!(stale.is_empty(), "not reproduced: {stale:?}");
}

#[test]
fn vesper_bindings_match_rust() {
    let entry = package().entry("binding_text", true);
    let (mut bad, mut cases, mut bytes) = (0, 0, 0usize);
    let mut abis = std::collections::BTreeMap::<String, usize>::new();
    for b in corpus() {
        *abis.entry(b.interface.abi.clone()).or_default() += 1;
        for o in variants(b) {
            cases += 1;
            let rust = rust_binding(&b.interface, &o);
            bytes += rust.len();
            let vesper = entry.text(&words::binding_input(&b.interface, &o));
            if let Some(d) = first_difference(&rust, &vesper) {
                bad += 1;
                if bad <= 5 {
                    eprintln!(
                        "binding: {} (types_path {:?}) differs at {d}",
                        b.library, o.types_path
                    );
                }
            }
        }
    }
    eprintln!(
        "bindings: {bad} of {cases} differ ({} libraries, {bytes} bytes, {abis:?})",
        corpus().len()
    );
    assert_eq!(bad, 0);
}

// ------------------------------------------------------------- directives

/// The input of `directives_dump`: the source, the `@TARGET@` and `@ABI@`
/// values and `vsys_target`'s error (empty on success), each a byte length
/// word and the bytes padded to a word.
fn directives_input(source: &str, target: Option<&str>) -> Vec<u8> {
    let (triple, abi, error) = match vesper::packages::vsys_target(target) {
        Ok((t, a)) => (t.to_string(), a.to_string(), String::new()),
        Err(e) => (String::new(), String::new(), e),
    };
    let mut out = vec![];
    for s in [source, &triple, &abi, &error] {
        out.extend((s.len() as u64).to_le_bytes());
        out.extend(s.as_bytes());
        while !out.len().is_multiple_of(8) {
            out.push(0);
        }
    }
    out
}

/// `Directives::parse` as the dump `parse_directives` writes. The `.vsys`
/// descriptor parse stays in Rust, so a `vsys` import shows its handler,
/// Rust path and filled-in text, not its library name and symbols.
fn directives_dump(source: &str, target: Option<&str>) -> String {
    use std::fmt::Write as _;
    let d = match vesper::native::export::Directives::parse(source, target) {
        Ok(d) => d,
        Err(e) => return format!("error {e}\n"),
    };
    let mut o = format!(
        "abi {}\noptions {}\n",
        d.abi.map_or("none".to_string(), |a| a.to_string()),
        d.option_mirrors as u8
    );
    for i in &d.instances {
        let _ = writeln!(
            o,
            "instance {} {} {} {}",
            i.name.as_deref().unwrap_or("-"),
            i.function,
            i.spelling(),
            i.alias()
        );
    }
    for l in &d.links {
        let _ = writeln!(
            o,
            "link {} {} {}",
            l.library,
            l.handler.map_or("-", |h| h.name()),
            l.rust_path.as_deref().unwrap_or("-")
        );
    }
    for v in &d.vsys {
        let _ = writeln!(
            o,
            "vsys {} {} {}",
            v.handler.name(),
            v.rust_path.as_deref().unwrap_or("-"),
            v.source.len()
        );
        o.push_str(&v.source);
    }
    o
}

/// Every `.ves` source under crates/, packages/, examples/ and tests/ that
/// names an `@export` directive.
fn directive_sources() -> Vec<(String, String)> {
    let mut out = vec![];
    let mut todo: Vec<PathBuf> = ["crates", "packages", "examples", "tests"]
        .iter()
        .map(|d| repo().join(d))
        .collect();
    while let Some(dir) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "target") {
                    todo.push(p);
                }
            } else if p.extension().is_some_and(|x| x == "ves")
                && let Ok(text) = std::fs::read_to_string(&p)
                && text.contains("// @export")
            {
                out.push((p.display().to_string(), text));
            }
        }
    }
    out.sort();
    out
}

/// Directive lines that exercise every branch, refusals included. The
/// `.vsys` bodies are valid descriptors (their parse is Rust's).
const DIRECTIVE_CASES: &[&str] = &[
    "@export(abi 3 options); @export(instance largest_u64 = largest[u64])\n",
    "@ export(\n    abi 4\n);\r\n// @export instance pair[(u8, u16), Option[u32]]\n",
    "// @export abi 4\n@export(abi 3)\n",
    "@export(vsys Clock isolated(mpk) rust=crate::shim)\n",
    "@export(vsys Clock isolated ( mpk ) rust = crate :: shim)\n",
    "fn ordinary() { \"@export(abi 3)\"; @export(abi 4); }\n@export(abi 3)\n",
    "// @export abi 3\n",
    "// @export abi 4\n",
    "// @export abi 3 options\n",
    "// @export abi 3 options options\n",
    "// @export abi 5\n",
    "// @export abi\n",
    "// @export abi 3\n// @export abi 4\n",
    "// @export abi 3 fast\n",
    "// @export abilities\n",
    "  \t// @export abi 3   \r\n",
    "// @export instance largest_u64 = largest[u64]\n",
    "// @export instance largest[i32]\n",
    "// @export instance pair[(u8, u16), Option[u32]]\n",
    "// @export instance unit[()]\n",
    "// @export instance one[(u8)]\n",
    "// @export instance one[(u8,)]\n",
    "// @export instance nested[Result[Option[u8], (i64, bool)]]\n",
    "// @export instance trailing[u8,]\n",
    "// @export instance lit[Words[3]]\n",
    "// @export instance Bad = f[u8]\n",
    "// @export instance = f[u8]\n",
    "// @export instance f(u8)\n",
    "// @export instance f[u8\n",
    "// @export instance [u8]\n",
    "// @export instance f g[u8]\n",
    "// @export instance f[]\n",
    "// @export instance f[u8 u16]\n",
    "// @export instance f[,]\n",
    "// @export instance mixed_Case[MyType, my_type]\n",
    "// @export instance lower_args[my_type[u8]]\n",
    "// @export vsys Clock direct rust=crate::shim\n",
    "// @export vsys Clock isolated(mpk)\n",
    "// @export vsys Clock\n",
    "// @export vsys Clock direct direct\n",
    "// @export vsys Clock rust=\n",
    "// @export vsys Clock rust=a rust=b\n",
    "// @export vsys Clock\n// @export vsys Clock direct\n",
    "// @export vsys Clock\n// @export vsys Timer rust=t\n",
    "// @export vsys\n",
    "// @export vsys indirect\n",
    "// @export vsys direct fast\n",
    "// @export vsys direct rust=\n",
    "// @export frobnicate\n",
    "// @export\n",
    "fn f() -> Unit {\n    ()\n}\n// not // @export abi 3\n",
    "// @export vsys direct rust=crate::shim rust=crate::other\n// | sys library Clock (target = \"@TARGET@\", abi = \"@ABI@\", link = \"static\",\n// |     name = \"vesper_port_pilot\", artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {\n// |     fn pilot_clock_ticks() -> ForeignVal[u64];\n// | }\nfn after() -> Unit {\n    ()\n}\n",
    "// @export vsys isolated(mpk)\n  // |sys library Clock (target = \"@TARGET@\", abi = \"@ABI@\", link = \"static\",\n// |  name = \"c\", artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {\n// |  fn c_ticks() -> ForeignVal[u64];\n// | }\n",
    "@export(vsys isolated(mpk));\n  // |sys library Clock (target = \"@TARGET@\", abi = \"@ABI@\", link = \"static\",\n// |  name = \"c\", artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {\n// |  fn c_ticks() -> ForeignVal[u64];\n// | }\n",
];

#[test]
fn vesper_directives_match_rust() {
    let entry = package().entry("directives_dump", true);
    let mut cases: Vec<(String, String, Option<&str>)> = directive_sources()
        .into_iter()
        .map(|(p, t)| (p, t, None))
        .collect();
    for (i, c) in DIRECTIVE_CASES.iter().enumerate() {
        cases.push((format!("case {i}"), c.to_string(), None));
    }
    // The vsys cases again for the other hosted targets and a bad one.
    let vsys: Vec<_> = DIRECTIVE_CASES
        .iter()
        .filter(|c| c.contains("// |"))
        .collect();
    for target in [
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
        "riscv64gc-unknown-linux-gnu",
        "not-a-target",
    ] {
        for (i, c) in vsys.iter().enumerate() {
            cases.push((format!("vsys {i} on {target}"), c.to_string(), Some(target)));
        }
    }
    let (mut bad, mut errors) = (0, 0);
    for (name, source, target) in &cases {
        let rust = directives_dump(source, *target);
        errors += rust.starts_with("error ") as usize;
        let vesper = entry.text(&directives_input(source, *target));
        if let Some(d) = first_difference(&rust, &vesper) {
            bad += 1;
            if bad <= 8 {
                eprintln!("directives: {name} differs at {d}\nrust:   {rust}vesper: {vesper}");
            }
        }
    }
    eprintln!(
        "directives: {bad} of {} sources differ ({errors} refused)",
        cases.len()
    );
    assert!(cases.len() > 60, "only {} cases", cases.len());
    assert_eq!(bad, 0);
}

// ----------------------------------------------------------------- timing

/// ABBA over the whole corpus (every library under its own options): the
/// Rust generator, against the Vesper generator alone (inputs encoded
/// beforehand) and with the encoding and the text unpacking included.
#[test]
#[ignore = "timing; CHECK_HARNESS_SPEED=1"]
fn binding_cost() {
    if !speed() {
        return;
    }
    let entry = package().entry("binding_text", true);
    let cases: Vec<(&LibraryInterface, BindingOptions)> = corpus()
        .iter()
        .map(|b| (&b.interface, options(b)))
        .collect();
    let inputs: Vec<Vec<u8>> = cases
        .iter()
        .map(|(i, o)| words::binding_input(i, o))
        .collect();
    let encode = time(|| {
        for (i, o) in &cases {
            std::hint::black_box(words::binding_input(i, o));
        }
    });
    eprintln!("encode: {encode:?} for {} libraries", cases.len());
    abba(
        "binding generator",
        &mut || {
            time(|| {
                for (i, o) in &cases {
                    std::hint::black_box(rust_binding(i, o));
                }
            })
        },
        &mut || {
            time(|| {
                for input in &inputs {
                    std::hint::black_box(entry.words(input));
                }
            })
        },
    );
    abba(
        "binding generator with encode and unpack",
        &mut || {
            time(|| {
                for (i, o) in &cases {
                    std::hint::black_box(rust_binding(i, o));
                }
            })
        },
        &mut || {
            time(|| {
                for (i, o) in &cases {
                    std::hint::black_box(entry.text(&words::binding_input(i, o)));
                }
            })
        },
    );
}

// ---------------------------------------------------------------- planner

/// What `plan_with` saw during one compile: its inputs as words, and the
/// Rust planner's answer.
type Seen = (
    Vec<u8>,
    Result<LibraryInterface, Vec<vesper::native::export::ExportError>>,
);

thread_local! {
    static SEEN: std::cell::RefCell<Vec<Seen>> = const { std::cell::RefCell::new(vec![]) };
    static PLAN_FULL: std::cell::RefCell<Vec<PlanCase>> = const { std::cell::RefCell::new(vec![]) };
}

/// Owned inputs for one `plan_native` call, for the `plan_cost` ABBA test.
struct PlanCase {
    world: vesper::check::World,
    public: std::collections::BTreeSet<String>,
    library: String,
    directives: vesper::native::export::Directives,
    input: Vec<u8>,
}

/// The `plan` hook of [`planned`]: records the inputs and the Rust answer,
/// then stops the compile (the object is not needed).
fn record_plan(
    world: &vesper::check::World,
    public: &std::collections::BTreeSet<String>,
    library: &str,
    directives: &vesper::native::export::Directives,
) -> Option<Result<LibraryInterface, Vec<vesper::native::export::ExportError>>> {
    let input = plan_words::plan_input(world, public, library, directives);
    let rust = vesper::native::export::plan_native(world, public, library, directives);
    SEEN.with(|s| s.borrow_mut().push((input, rust)));
    Some(Err(vec![]))
}

/// The `plan` hook of [`plan_cost`]: records owned planner inputs.
fn record_plan_case(
    world: &vesper::check::World,
    public: &std::collections::BTreeSet<String>,
    library: &str,
    directives: &vesper::native::export::Directives,
) -> Option<Result<LibraryInterface, Vec<vesper::native::export::ExportError>>> {
    let input = plan_words::plan_input(world, public, library, directives);
    PLAN_FULL.with(|s| {
        s.borrow_mut().push(PlanCase {
            world: world.clone(),
            public: public.clone(),
            library: library.to_string(),
            directives: directives.clone(),
            input,
        });
    });
    Some(Err(vec![]))
}

/// A `plan` hook of `CodegenHooks`.
type PlanHook = fn(
    &vesper::check::World,
    &std::collections::BTreeSet<String>,
    &str,
    &vesper::native::export::Directives,
) -> Option<Result<LibraryInterface, Vec<vesper::native::export::ExportError>>>;

/// Runs `compile_source_with` under a `plan` hook for `source` as `library`.
fn run_plan_hook(source: &str, library: &str, hook: PlanHook) -> Result<(), String> {
    let options = vesper::native::export::LibraryOptions {
        library,
        target: None,
        optimize: false,
    };
    let hooks = vesper::codegen_swap::CodegenHooks {
        plan: Some(hook),
        ..Default::default()
    };
    vesper::codegen_swap::with_hooks(hooks, || {
        vesper::native::export::compile_source_with("plan.ves", source, &options, &[])
    })
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// The plans `vesper build --lib` makes compiling `source` as `library`.
fn planned(source: &str, library: &str) -> Vec<Seen> {
    SEEN.with(|s| s.borrow_mut().clear());
    let r = run_plan_hook(source, library, record_plan);
    let seen = SEEN.with(|s| std::mem::take(&mut *s.borrow_mut()));
    if seen.is_empty()
        && let Err(e) = r
    {
        eprintln!("plan: {library} was never planned: {e}");
    }
    seen
}

/// Sources the planner refuses (or plans in an unusual way), one rule each.
const PLAN_CASES: &[(&str, &str)] = &[
    ("Bad-Name", "pub fn f() -> i64 { 1 }\n"),
    ("empty", "fn hidden() -> i64 { 1 }\n"),
    (
        "generic",
        "pub fn id[T](in x: T) -> i64 { 1 }\npub fn one() -> i64 { 1 }\n",
    ),
    (
        "effect",
        "effect Log { fn log(x: i64) -> Unit; }\npub fn f() -> Unit eff [Log] { Log::log(1) }\n",
    ),
    (
        "fail",
        "enum E { A, B(i64) }\npub fn f(x: i64) -> i64 eff [Fail[E]] { x }\n",
    ),
    (
        "failseq",
        "pub fn f(x: i64) -> i64 eff [Fail[ChunkSeq[i64]]] { x }\n",
    ),
    (
        "seqs",
        "pub fn total(in xs: Slice[i64]) -> i64 { let mut t: i64 = 0; for i in 0..xs.len() { t = wrapping_add(t, match xs.try_get(i) { Option::Some(v) => v, Option::None => 0 }); } t }\npub fn make(n: u64) -> ChunkSeq[i64] { ChunkSeq::with_capacity[i64](n) }\n",
    ),
    (
        "strings",
        "pub fn len(in s: Str) -> u64 { s.len() }\npub fn grow(inout s: String) -> Unit { s.push_str(\"x\") }\n",
    ),
    ("strview", "pub fn f() -> Str { \"x\" }\n"),
    (
        "handles",
        "struct Bag { items: ChunkSeq[i64], name: String }\npub fn new_bag() -> Bag { Bag { items: ChunkSeq::new[i64](), name: String::new() } }\npub fn count(in b: Bag) -> u64 { b.items.len() }\npub fn eat(sink b: Bag) -> Unit { () }\n",
    ),
    (
        "linear",
        "linear struct Token { id: i64 }\npub fn mint() -> Token { Token { id: 1 } }\npub fn burn(sink t: Token) -> i64 { let Token { id } = t; id }\n",
    ),
    (
        "copies",
        "struct P { x: i64, y: f64 }\nenum Shape { Dot, Line(P, P) }\nstruct Empty {}\npub fn mid(a: P, b: P) -> P { P { x: a.x, y: b.y } }\npub fn shape(s: Shape) -> i64 { 0 }\npub fn empty(e: Empty) -> i64 { 0 }\npub fn opt(x: Option[i64]) -> Result[i64, bool] { Result::Ok(1) }\npub fn pair(t: (i64, bool)) -> (i64, bool) { t }\n",
    ),
    (
        "v3",
        "// @export abi 3 options\ncopy struct P { x: i64, y: f64 }\nenum Shape { Dot, Line(P, P) }\npub fn mid(inout a: P, in b: P) -> P { P { x: a.x, y: b.y } }\npub fn first(in ps: Slice[P]) -> Option[P] { Option::None }\npub fn opt(in x: Option[i64]) -> Result[i64, bool] { Result::Ok(1) }\npub fn shape(s: Shape) -> i64 { 0 }\n",
    ),
    (
        "v4",
        "// @export abi 4\nstruct Bag { items: ChunkSeq[i64] }\npub fn new_bag() -> Bag { Bag { items: ChunkSeq::new[i64]() } }\npub fn count(in b: Bag) -> u64 { b.items.len() }\n",
    ),
    (
        "wide",
        "pub fn add(a: i128, b: u128) -> i128 { a }\nstruct W { lo: i128, hi: u64 }\npub fn w(x: W) -> u64 { x.hi }\n",
    ),
    (
        "unit",
        "pub fn nothing() -> Unit { () }\npub fn flag(b: bool) -> bool { b }\n",
    ),
    ("never", "pub fn boom() -> Never { loop { } }\n"),
    (
        "generic_type",
        "struct G[T] { v: T }\npub fn g(x: G[i64]) -> i64 { x.v }\n",
    ),
    (
        "boxes",
        "struct Node { v: i64, next: Option[Box[Node]] }\npub fn leaf(v: i64) -> Node { Node { v: v, next: Option::None } }\npub fn val(in n: Node) -> i64 { n.v }\npub fn boxed(v: i64) -> Box[i64] { Box::new(v) }\n",
    ),
    (
        "seq_of_handles",
        "struct H { s: String }\npub fn hs() -> ChunkSeq[H] { ChunkSeq::new[H]() }\n",
    ),
    (
        "instances",
        "// @export instance first[i64]\n// @export instance first_bool = first[bool]\n// @export instance first_again = first[i64]\npub fn first[T](in xs: Slice[T]) -> u64 { xs.len() }\n",
    ),
    (
        "copy_structs",
        "copy struct P { x: i64, y: f64 }\ncopy struct Q { p: P, n: u8 }\npub fn q(a: P) -> Q { Q { p: a, n: 1 } }\npub fn ps(in xs: Slice[P]) -> u64 { xs.len() }\n",
    ),
    (
        "v3_plain",
        "// @export abi 3\ncopy struct P { x: i64 }\ncopy struct E0 {}\nenum K { A, B }\npub fn p(inout a: P, e: E0, k: K) -> Option[P] { Option::None }\n",
    ),
    (
        "tuple_handle",
        "struct H { s: String }\npub fn two() -> (H, Option[H]) { (H { s: String::new() }, Option::None) }\npub fn bad() -> (H, Box[i64]) { (H { s: String::new() }, Box::new(1)) }\n",
    ),
];

/// The planner cases, then every selected single-file port's source, as
/// (library, source).
fn plan_sources() -> Vec<(String, String)> {
    // Tests call this in parallel: each call writes its own joined sources.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let call = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let scratch = std::env::temp_dir().join(format!("vesper-plan-{}-{call}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("scratch directory");
    let mut sources: Vec<(String, String)> = PLAN_CASES
        .iter()
        .map(|(l, s)| (l.to_string(), s.to_string()))
        .collect();
    for port in PORTS.iter().filter(|p| selected(p.1)) {
        let input = port_input(port, &repo(), &scratch).unwrap();
        // A package port goes through the CLI's package assembly, which the
        // hybrid's tests/codegen_export.rs covers.
        if input.is_dir() {
            continue;
        }
        let text = std::fs::read_to_string(&input).unwrap();
        sources.push((port.1.to_string(), text));
    }
    let _ = std::fs::remove_dir_all(&scratch);
    sources
}

#[test]
fn vesper_plans_match_rust() {
    let entry = package().entry("export_plan", true);
    let sources = plan_sources();
    let (mut plans, mut bad, mut refused, mut none) = (0, 0, 0, vec![]);
    for (library, source) in &sources {
        let seen = planned(source, library);
        if seen.is_empty() {
            none.push(library.clone());
        }
        for (input, rust) in seen {
            plans += 1;
            refused += rust.is_err() as usize;
            let vesper = plan_words::decode_plan(&entry.words(&input));
            if std::env::var_os("PLAN_SHOW").is_some() {
                eprintln!("plan: {library}: {rust:?}");
            }
            if vesper != rust {
                bad += 1;
                if bad <= 5 {
                    eprintln!("plan: {library} differs\n rust:   {rust:?}\n vesper: {vesper:?}");
                }
            }
        }
    }
    eprintln!(
        "plans: {bad} of {plans} differ ({refused} refused; {} sources, {} never planned: {none:?})",
        sources.len(),
        none.len()
    );
    assert_eq!(bad, 0);
}

/// ABBA over every `plan_sources` compilation: the Rust planner against the
/// Vesper planner alone (encoded beforehand) and with input encoding + decode.
#[test]
#[ignore = "timing; CHECK_HARNESS_SPEED=1"]
fn plan_cost() {
    if !speed() {
        return;
    }
    let entry = package().entry("export_plan", true);
    let mut cases: Vec<PlanCase> = vec![];
    for (library, source) in &plan_sources() {
        PLAN_FULL.with(|s| s.borrow_mut().clear());
        let _ = run_plan_hook(source, library, record_plan_case);
        cases.extend(PLAN_FULL.with(|s| std::mem::take(&mut *s.borrow_mut())));
    }
    let encode = time(|| {
        for c in &cases {
            std::hint::black_box(plan_words::plan_input(
                &c.world,
                &c.public,
                &c.library,
                &c.directives,
            ));
        }
    });
    eprintln!("plan encode: {encode:?} for {} plans", cases.len());
    abba(
        "planner",
        &mut || {
            time(|| {
                for c in &cases {
                    let _ = std::hint::black_box(vesper::native::export::plan_native(
                        &c.world,
                        &c.public,
                        &c.library,
                        &c.directives,
                    ));
                }
            })
        },
        &mut || {
            time(|| {
                for c in &cases {
                    std::hint::black_box(entry.words(&c.input));
                }
            })
        },
    );
    abba(
        "planner with encode and decode",
        &mut || {
            time(|| {
                for c in &cases {
                    let _ = std::hint::black_box(vesper::native::export::plan_native(
                        &c.world,
                        &c.public,
                        &c.library,
                        &c.directives,
                    ));
                }
            })
        },
        &mut || {
            time(|| {
                for c in &cases {
                    let input =
                        plan_words::plan_input(&c.world, &c.public, &c.library, &c.directives);
                    let _ = std::hint::black_box(plan_words::decode_plan(&entry.words(&input)));
                }
            })
        },
    );
}

/// A word of the harness's inputs and answers, in bytes.
const WORD_BYTES: usize = 8;
/// `plan_binding_input`'s status word when the planner exported.
const HANDOFF_OK: u64 = 1;

/// The planner's answer handed to the binding generator in Vesper
/// (handoff.ves, #2270) against Rust's `binding_input(decode_plan(answer))`,
/// for every plan of [`plan_sources`] and every binding-options variant.
#[test]
fn vesper_binding_inputs_match_rust() {
    let plan = package().entry("export_plan", true);
    let handoff = package().entry("plan_binding_input", true);
    let (mut inputs, mut refused, mut bad) = (0, 0, 0);
    for (library, source) in &plan_sources() {
        for (input, _) in planned(source, library) {
            let answer = plan.words(&input);
            let decoded = plan_words::decode_plan(&answer);
            for types_path in [None, Some("crate::alt::types")] {
                let mut request: Vec<u8> = vec![];
                request.extend((types_path.is_some() as u64).to_le_bytes());
                let path = types_path.unwrap_or("");
                request.extend((path.len() as u64).to_le_bytes());
                request.extend(path.as_bytes());
                while !request.len().is_multiple_of(WORD_BYTES) {
                    request.push(0);
                }
                for w in &answer {
                    request.extend(w.to_le_bytes());
                }
                let got = handoff.words(&request);
                let vesper = match got.first() {
                    Some(&HANDOFF_OK) => {
                        let len = got[1] as usize;
                        let mut b: Vec<u8> =
                            got[2..].iter().flat_map(|w| w.to_le_bytes()).collect();
                        b.truncate(len);
                        Some(b)
                    }
                    _ => None,
                };
                let rust = decoded.as_ref().ok().map(|i| {
                    words::binding_input(
                        i,
                        &BindingOptions {
                            types_path: types_path.map(str::to_string),
                        },
                    )
                });
                inputs += 1;
                refused += rust.is_none() as usize;
                if vesper != rust {
                    bad += 1;
                    if bad <= 5 {
                        eprintln!("binding input: {library} ({types_path:?}) differs");
                    }
                }
            }
        }
    }
    eprintln!("binding inputs: {bad} of {inputs} differ ({refused} refused plans)");
    assert!(inputs > refused);
    assert_eq!(bad, 0);
}

// ------------------------------------------------------------ interface file

/// `interface_json` in Vesper (json.ves) against serde_json, for every
/// library of the corpus and every interface the planner cases plan.
#[test]
fn vesper_interface_json_matches_rust() {
    let entry = package().entry("interface_text", true);
    let mut interfaces: Vec<(String, LibraryInterface)> = corpus()
        .iter()
        .map(|b| (b.library.to_string(), b.interface.clone()))
        .collect();
    for (library, source) in PLAN_CASES {
        for (_, plan) in planned(source, library) {
            if let Ok(i) = plan {
                interfaces.push((library.to_string(), i));
            }
        }
    }
    let (mut bad, mut bytes) = (0, 0);
    for (library, i) in &interfaces {
        let rust = vesper::native::export::interface_json(i).unwrap();
        bytes += rust.len();
        let vesper = entry.text(&words::binding_input(i, &BindingOptions::default()));
        if rust != vesper {
            bad += 1;
            if bad <= 5 {
                let d = first_difference(&rust, &vesper)
                    .unwrap_or_else(|| "in the line endings".into());
                eprintln!("interface: {library} differs {d}");
            }
        }
    }
    eprintln!(
        "interface files: {bad} of {} differ ({bytes} bytes)",
        interfaces.len()
    );
    assert_eq!(bad, 0);
}

/// ABBA over every corpus and planned library interface: Rust `interface_json`
/// against Vesper `interface_text` alone (encoded beforehand) and with
/// input encoding + UTF-8 decode.
#[test]
#[ignore = "timing; CHECK_HARNESS_SPEED=1"]
fn interface_json_cost() {
    if !speed() {
        return;
    }
    let entry = package().entry("interface_text", true);
    let mut interfaces: Vec<LibraryInterface> =
        corpus().iter().map(|b| b.interface.clone()).collect();
    for (library, source) in PLAN_CASES {
        for (_, plan) in planned(source, library) {
            if let Ok(i) = plan {
                interfaces.push(i);
            }
        }
    }
    let inputs: Vec<Vec<u8>> = interfaces
        .iter()
        .map(|i| words::binding_input(i, &BindingOptions::default()))
        .collect();
    let encode = time(|| {
        for i in &interfaces {
            std::hint::black_box(words::binding_input(i, &BindingOptions::default()));
        }
    });
    eprintln!(
        "interface encode: {encode:?} for {} interfaces",
        interfaces.len()
    );
    abba(
        "interface-writer",
        &mut || {
            time(|| {
                for i in &interfaces {
                    let _ =
                        std::hint::black_box(vesper::native::export::interface_json(i).unwrap());
                }
            })
        },
        &mut || {
            time(|| {
                for input in &inputs {
                    std::hint::black_box(entry.text(input));
                }
            })
        },
    );
    abba(
        "interface-writer-with-encode",
        &mut || {
            time(|| {
                for i in &interfaces {
                    let _ =
                        std::hint::black_box(vesper::native::export::interface_json(i).unwrap());
                }
            })
        },
        &mut || {
            time(|| {
                for i in &interfaces {
                    let input = words::binding_input(i, &BindingOptions::default());
                    std::hint::black_box(entry.text(&input));
                }
            })
        },
    );
}

// ------------------------------------------------- Stage 2 front end (1b)

/// The driver of `@vesper/export-build` (bootstrap switch slice 1b, #2270):
/// `driver <package> <library> <triple> <interface out> <binding out>
/// [types path]` writes each requested file for target `triple` from Stage 2's front end and exits 0, or exits with
/// the reason it declined (`DECLINE_*` in packages/vesper-export-build).
const EXPORT_BUILD_DRIVER: &str = r#"use @vesper/export-build::{export_selected_files_dir};
use @vesper-std/env::{arg_bytes, arg_count};
use @vesper-std/fs::{IoError, write_path};

fn arg(i: u64) -> ChunkSeq[u8] eff [Ffi[StdEnv]] {
    match arg_bytes(i) {
        Option::Some(a) => a,
        Option::None => ChunkSeq::new[u8](),
    }
}

pub fn main() -> u64 eff [Ffi[StdFs], Ffi[StdEnv]] {
    let root = arg(1);
    let library = arg(2);
    let triple = arg(3);
    let interface = arg(4);
    let binding = arg(5);
    let types = arg(6);
    let want_interface = interface.len() != 0;
    let want_binding = binding.len() != 0;
    let files = export_selected_files_dir(
        in root.as_slice(),
        in library.as_slice(),
        in triple.as_slice(),
        arg_count() > 6,
        in types.as_slice(),
        want_interface,
        want_binding
    );
    if files.declined != 0 {
        return widen_u64(files.declined);
    }
    if files.native.len() == 0 || (!want_interface && files.interface.len() != 0)
        || (!want_binding && files.binding.len() != 0)
    {
        return 255;
    }
    handle Fail[IoError] in {
        if want_interface {
            write_path(in interface.as_slice(), in files.interface.as_slice());
        }
        if want_binding {
            write_path(in binding.as_slice(), in files.binding.as_slice());
        }
    } with {
        return v => v,
        raise(_e, _k) => {},
    }
    0
}
"#;

/// The reasons `@vesper/export-build` declines a library, by exit status.
const DECLINE_REASONS: &[&str] = &[
    "",
    "the package graph does not load in Stage 2",
    "a .vsys library does not read or scan",
    "directives Stage 2 cannot follow (an instance Rust refuses, a link to no import, a body that does not parse)",
    "a Box type Stage 2 does not declare",
    "fip functions",
    "the planner refused it",
    "syntax or assembly errors",
    "a target without .vsys support",
];

/// The libraries Stage 2's front end must build byte-identically today (every
/// port in `PORTS` since the hybrid's four left), so a regression that declines
/// more of them fails.
const MIN_STAGE2_EXPORTS: usize = 49;

fn build_export_driver(dir: &Path) -> PathBuf {
    let package = dir.join("driver");
    std::fs::create_dir_all(package.join("src")).unwrap();
    let path = |p: &str| serde_json::to_string(repo().join(p).to_str().unwrap()).unwrap();
    std::fs::write(
        package.join("Loom.toml"),
        format!(
            "[package]\nname = \"@test/export-build-driver\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n\
             [dependencies]\n\
             \"@vesper/export-build\" = {{ version = \"^0.1\", path = {} }}\n\
             \"@vesper-std/env\" = {{ version = \"^0.1\", path = {} }}\n\
             \"@vesper-std/fs\" = {{ version = \"^0.1\", path = {} }}\n",
            path("packages/vesper-export-build"),
            path("packages/vesper-std/env"),
            path("packages/vesper-std/fs"),
        ),
    )
    .unwrap();
    std::fs::write(package.join("src/main.ves"), EXPORT_BUILD_DRIVER).unwrap();
    let binary = dir.join("export-build-driver");
    let out = Command::new(env!("CARGO_BIN_EXE_vesper"))
        .arg("build")
        .arg(&package)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    binary
}

/// `vesper build --lib`'s `--interface` and `--rust-binding` files built
/// from Stage 2's front end (@vesper/export-build: loader, assembly,
/// collect, `mode_of`, check-layout, then @vesper/codegen-export's planner,
/// handoff, interface file and binding) against the Rust CLI's, for every
/// library of the corpus. A single-file library is built as a package
/// whose `src/lib.ves` is the file.
#[cfg(unix)]
#[test]
fn stage2_export_files_match_rust() {
    let scratch = std::env::temp_dir().join(format!("vesper-export-build-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let driver = build_export_driver(&scratch);
    let (triple, _) = vesper::packages::vsys_target(None).unwrap();
    let (mut same, mut bad) = (0, 0);
    let mut declined: Vec<(&str, &str)> = vec![];
    let mut checked_selections = [false; 2];
    for b in corpus() {
        let input = port_input(b.port, &repo(), &scratch).unwrap();
        let root = if input.is_dir() {
            input
        } else {
            let package = scratch.join(format!("pkg-{}", b.library));
            std::fs::create_dir_all(package.join("src")).unwrap();
            std::fs::write(
                package.join("Loom.toml"),
                format!(
                    "[package]\nname = \"@port/{}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
                    b.library.replace('_', "-")
                ),
            )
            .unwrap();
            std::fs::copy(&input, package.join("src/lib.ves")).unwrap();
            package
        };
        let json = scratch.join(format!("{}.stage2.json", b.library));
        let rs = scratch.join(format!("{}.stage2.rs", b.library));
        let mut run = Command::new(&driver);
        run.arg(&root)
            .arg(b.library)
            .arg(triple)
            .arg(&json)
            .arg(&rs);
        if let Some(t) = b.rust_types {
            run.arg(t);
        }
        let status = run.status().unwrap();
        match status.code() {
            Some(0) => {}
            Some(c) => {
                let why = DECLINE_REASONS.get(c as usize).copied().unwrap_or("?");
                declined.push((b.library, why));
                continue;
            }
            None => panic!("{}: the driver was killed", b.library),
        }
        let rust_binding = rust_binding(&b.interface, &options(b));
        let vesper_json = std::fs::read_to_string(&json).unwrap();
        let vesper_binding = std::fs::read_to_string(&rs).unwrap();
        if vesper_json == b.json && vesper_binding == rust_binding {
            same += 1;
            let kind = usize::from(b.rust_types.is_some());
            if !checked_selections[kind] {
                checked_selections[kind] = true;
                for (want_json, want_binding) in [(true, false), (false, true), (false, false)] {
                    let selected_json = scratch.join("selected.json");
                    let selected_binding = scratch.join("selected.rs");
                    let absent = Path::new("");
                    let mut run = Command::new(&driver);
                    run.arg(&root)
                        .arg(b.library)
                        .arg(triple)
                        .arg(if want_json { &selected_json } else { absent })
                        .arg(if want_binding {
                            &selected_binding
                        } else {
                            absent
                        });
                    if let Some(types) = b.rust_types {
                        run.arg(types);
                    }
                    assert!(run.status().unwrap().success());
                    if want_json {
                        assert_eq!(std::fs::read_to_string(&selected_json).unwrap(), b.json);
                        std::fs::remove_file(selected_json).unwrap();
                    }
                    if want_binding {
                        assert_eq!(
                            std::fs::read_to_string(&selected_binding).unwrap(),
                            rust_binding
                        );
                        std::fs::remove_file(selected_binding).unwrap();
                    }
                }
            }
        } else {
            bad += 1;
            if bad <= 5 {
                let d = first_difference(&b.json, &vesper_json)
                    .or_else(|| first_difference(&rust_binding, &vesper_binding))
                    .unwrap_or_else(|| "in the line endings".into());
                eprintln!("stage2 export: {} differs {d}", b.library);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    for (library, why) in &declined {
        eprintln!("stage2 export: {library} declined: {why}");
    }
    eprintln!(
        "stage2 export files: {same} identical, {bad} differ, {} declined of {}",
        declined.len(),
        corpus().len()
    );
    assert_eq!(bad, 0);
    if corpus().len() == PORTS.len() {
        assert!(same >= MIN_STAGE2_EXPORTS, "only {same} libraries built");
    }
}
