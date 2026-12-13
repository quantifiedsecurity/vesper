//! The shared differential harness of self-hosting wave SH2 (lane 4, #1176).
//!
//! Every SH2 checker port runs a Vesper module against the Rust code it
//! replaces over the compiler's own inputs. This module does the common
//! part: it loads the corpus (every checked single-file program under
//! `tests/fixtures` and `examples`, and every Loom package under `packages`
//! and `crates`), encodes a world's names, types and tables as one `Str` of
//! little-endian words for `@vesper/check-data`'s decoder (`read_ctx` in
//! `packages/vesper-check-data/src/input.ves`), compiles a package entry,
//! calls it with that `Str`, and compares a digest or a text against Rust.
//! It also has the census's IR mutants, a stride for callgrind runs and ABBA
//! timing. `packages/vesper-check-data/README.md` documents it for lanes
//! 5-14; include it with
//! `#[path = "common/check_harness.rs"] mod check_harness;`.
//!
//! Environment:
//! - `CHECK_HARNESS_STRIDE=n` keeps every n-th file and package (callgrind).
//! - `CHECK_HARNESS_MUTANTS=n` adds n IR mutants of each world ([`ir_cases`]).
//! - `CHECK_HARNESS_SPEED=1` runs the ABBA timings of the ignored tests.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

#[path = "flip_gate.rs"]
pub mod flip_gate;
use vesper::ast::{Effects, Function, Mode, Pass, Type};
use vesper::check::World;
use vesper::{check, ffi_lowering, native, packages};

/// The name prefix of the items the Rust parser lowers a generator to (its
/// frame, continuation and their methods: `FRAME_PREFIX` of
/// crates/vesper-syntax/src/parser/generators.rs).
pub const GENERATOR_FRAME_PREFIX: &str = "_generator_";

/// Whether the Rust parser lowered a generator of `m` to a frame. The Rust
/// and Vesper lowerings agree on what a generator means but not on its
/// frame's layout, names or spans, so the declaration differentials leave
/// such a module to the AST differential, which compares generators up to
/// their generated names and frames (#5748), and to the run differentials,
/// which compare behaviour.
pub fn has_generator_frames(m: &vesper::ast::Module) -> bool {
    m.items.iter().any(|item| match item {
        vesper::ast::Item::Adt(a) => a.name.starts_with(GENERATOR_FRAME_PREFIX),
        vesper::ast::Item::Function(f) => f.name.starts_with(GENERATOR_FRAME_PREFIX),
        _ => false,
    })
}

pub fn repo() -> PathBuf {
    // The root package's tests, or a workspace crate's that includes this
    // file by path (crates/vesper-codegen-swap-test, #1275): the nearest
    // ancestor that holds the corpus's `packages/`.
    // Under Bazel `CARGO_MANIFEST_DIR` is `.` (tests start in their
    // package directory), so the search starts from its absolute form.
    let dir = std::path::absolute(env!("CARGO_MANIFEST_DIR"))
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    dir.ancestors()
        .find(|d| d.join("packages").is_dir() && d.join("examples").is_dir())
        .map_or_else(|| dir.clone(), Path::to_path_buf)
}

fn env_usize(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

// ------------------------------------------------------------------ corpus

/// One checked corpus world: a single-file program or a Loom package.
pub struct Case {
    /// Repository-relative path; packages end in `/`.
    pub name: String,
    pub module: vesper::ast::Module,
    pub world: World,
}

/// Packages the Rust checker rejects (thousands of diagnostics, starting
/// with the `Ffi` effect it does not know), so [`corpus`] would drop them
/// anyway. Each takes 20 to 30 seconds and 1 to 3 GB to reject, and when
/// the corpus workers check two or three of them at once the load passes
/// 14 GB, more than a 15 GB cloud session has. Adding
/// `packages/vesper-tempest` (#3031) moved them onto overlapping workers.
/// Remove an entry once the Rust checker accepts that package.
const RUST_CHECKER_REJECTS: &[&str] = &["packages/vesper-cli", "packages/vesper-driver-passes"];

/// The corpus files and package directories, in path order.
fn corpus_paths() -> (Vec<PathBuf>, Vec<PathBuf>) {
    fn walk(dir: &Path, files: &mut Vec<PathBuf>, pkgs: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.path());
        for e in entries {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if matches!(&*name, "target" | ".git" | "node_modules")
                    || name.starts_with("bazel-")
                {
                    continue;
                }
                if p.join("Loom.toml").exists() {
                    if !RUST_CHECKER_REJECTS.contains(&relative(&p).as_str()) {
                        pkgs.push(p.clone());
                    }
                    continue;
                }
                walk(&p, files, pkgs);
            } else if p.extension().is_some_and(|e| e == "ves") {
                files.push(p);
            }
        }
    }
    let mut files = vec![];
    let mut pkgs = vec![];
    for d in ["tests/fixtures", "examples", "packages", "crates"] {
        walk(&repo().join(d), &mut files, &mut pkgs);
    }
    let stride = env_usize("CHECK_HARNESS_STRIDE", 1).max(1);
    (
        files.into_iter().step_by(stride).collect(),
        pkgs.into_iter().step_by(stride).collect(),
    )
}

fn relative(p: &Path) -> String {
    p.strip_prefix(repo())
        .unwrap_or(p)
        .display()
        .to_string()
        .replace('\\', "/")
}

thread_local! {
    static QUIET_PANICS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with this thread's panics unreported, for corpus work where
/// some programs are expected to panic (and are caught and skipped).
///
/// The panic hook is process-wide, and libtest runs a binary's tests on
/// threads of one process. Swapping in a silent hook around the corpus load
/// also silenced every other test's panics meanwhile, and a nested swap
/// could leave it silent for good: a main-push failure of
/// `certificates_match_rust_on_random_programs` after #1997 printed no
/// message at all. So the hook is installed once and stays, and it skips
/// only threads inside `quietly`.
pub fn quietly<T>(f: impl FnOnce() -> T) -> T {
    let _quiet = quiet_panics();
    f()
}

/// Leaves this thread's panics unreported until the guard drops, as
/// [`quietly`] does for a closure. Other threads still report theirs.
pub fn quiet_panics() -> QuietPanics {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let report = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !QUIET_PANICS.with(std::cell::Cell::get) {
                report(info);
            }
        }));
    });
    QuietPanics(QUIET_PANICS.with(|q| q.replace(true)))
}

/// The guard of [`quiet_panics`]: dropping it restores whether this thread
/// reported panics before.
#[must_use = "panics are quiet only while the guard lives"]
pub struct QuietPanics(bool);

impl Drop for QuietPanics {
    fn drop(&mut self) {
        QUIET_PANICS.with(|q| q.set(self.0));
    }
}

/// `f` of every corpus program that parses and checks with no diagnostics
/// (the programs of [`corpus`]), given the module and its expression types,
/// in corpus order. Each program is parsed and checked once, on a few
/// worker threads, and nothing is kept: for tests that need the checker's
/// types, which [`corpus`] does not keep. A panic in parse, check or `f`
/// skips the program.
#[allow(dead_code)]
pub fn map_checked_corpus<T: Send>(
    f: impl Fn(vesper::ast::Module, &vesper::ast::TypeMap) -> T + Sync,
) -> Vec<T> {
    let (files, pkgs) = corpus_paths();
    let programs: Vec<(PathBuf, bool)> = files
        .into_iter()
        .map(|p| (p, false))
        .chain(pkgs.into_iter().map(|p| (p, true)))
        .collect();
    let one = |path: &Path, package: bool| -> Option<T> {
        let module = if package {
            let a = packages::load(path).ok()?;
            if !a.ok() {
                return None;
            }
            a.module
        } else {
            let src = std::fs::read_to_string(path).ok()?;
            if src.len() > 1 << 20 {
                return None;
            }
            let parsed = vesper::parser::parse(&src);
            if !parsed.diagnostics.is_empty() {
                return None;
            }
            parsed.module
        };
        let checked = check::check(&module);
        if !checked.diagnostics.is_empty() {
            return None;
        }
        Some(f(module, &checked.expression_types))
    };
    let mut out = in_parallel(&programs, |(p, package)| one(p, *package));
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, t)| t).collect()
}

/// The corpus programs in corpus order: the files, then the package
/// directories (`true`).
fn corpus_programs() -> Vec<(PathBuf, bool)> {
    let (files, pkgs) = corpus_paths();
    files
        .into_iter()
        .map(|p| (p, false))
        .chain(pkgs.into_iter().map(|p| (p, true)))
        .collect()
}

/// The program at `path` parsed and checked, or `None` when it does not
/// load, parse or check with no diagnostics.
fn check_case(path: &Path, package: bool, entry: Option<fn(&Function) -> bool>) -> Option<Case> {
    let (module, name) = if package {
        let a = packages::load(path).ok()?;
        if !a.ok() {
            return None;
        }
        (a.module, relative(path) + "/")
    } else {
        let src = std::fs::read_to_string(path).ok()?;
        if src.len() > 1 << 20 {
            return None;
        }
        let parsed = vesper::parser::parse(&src);
        if !parsed.diagnostics.is_empty() {
            return None;
        }
        (parsed.module, relative(path))
    };
    if entry.is_some_and(|accept| {
        !module
            .items
            .iter()
            .any(|item| matches!(item, vesper::ast::Item::Function(f) if accept(f)))
    }) {
        return None;
    }
    let checked = check::check(&module);
    checked.diagnostics.is_empty().then_some(Case {
        name,
        module,
        world: checked.world,
    })
}

/// Select a seed for synthetic mutants without materializing every later
/// package. Use the same order and admission test as the streamed corpus.
#[allow(dead_code)]
pub fn first_corpus_case(accept: impl Fn(&Case) -> bool) -> Option<Case> {
    corpus_programs().into_iter().find_map(|(path, package)| {
        let case = quietly(|| std::panic::catch_unwind(|| check_case(&path, package, None)))
            .ok()
            .flatten()?;
        accept(&case).then_some(case)
    })
}

/// The corpus file at repository-relative `name` as [`corpus`] holds it,
/// or loaded from its file when `CHECK_HARNESS_STRIDE` sampled it out, so
/// a sampled run still compares the few worlds a test pins for an op that
/// most worlds never reach. `None` when it does not parse and check.
#[allow(dead_code)]
pub fn pinned_case(name: &str) -> Option<&'static Case> {
    if let Some(case) = corpus().iter().find(|c| c.name == name) {
        return Some(case);
    }
    let case = check_case(&repo().join(name), false, None)?;
    Some(Box::leak(Box::new(case)))
}

/// Every corpus program that parses and checks with no diagnostics, loaded
/// once per test binary. Under Bazel the corpus is what the test's data
/// declares (the root package's files), so its size differs from Cargo's.
///
/// It keeps every world for the life of the process. A test that uses
/// each world once or keeps a sample should stream them with
/// [`for_each_corpus_case`] or [`corpus_cases_where`] instead, so it fits a
/// Claude cloud session (#3050).
#[allow(dead_code)]
pub fn corpus() -> &'static [Case] {
    static CORPUS: OnceLock<Vec<Case>> = OnceLock::new();
    CORPUS.get_or_init(|| {
        // Parse and check on a few worker threads (most of a corpus test's
        // fixed cost; #1519), keeping corpus order.
        let mut out = in_parallel(&corpus_programs(), |(p, package)| {
            check_case(p, *package, None)
        });
        out.sort_by_key(|(i, _)| *i);
        out.into_iter().map(|(_, c)| c).collect()
    })
}

/// Most corpus loader threads: the parse and check of a corpus program is
/// most of a corpus test's fixed cost (#1519).
const MAX_LOAD_WORKERS: usize = 8;

/// Environment variable that lowers [`MAX_LOAD_WORKERS`] for a test whose
/// Bazel memory reservation cannot hold several large packages being checked
/// at once (1 to 3 GiB each). The free-memory gate below looks at the whole
/// machine, so on a 32 GiB runner it never waits and the loaders take memory
/// other tests have reserved (#6587).
const LOAD_WORKERS_ENV: &str = "CHECK_HARNESS_LOAD_WORKERS";

fn load_workers() -> usize {
    env_usize(LOAD_WORKERS_ENV, MAX_LOAD_WORKERS).clamp(1, MAX_LOAD_WORKERS)
}

/// Stack of a corpus loader thread: the deepest packages recurse far in
/// the checker.
pub const LOAD_STACK_BYTES: usize = 256 << 20;

/// Free memory a loader thread waits for before it starts another
/// program while another is loading. Large packages take 1-3 GiB each
/// while they check: before [`RUST_CHECKER_REJECTS`], four loaders at
/// once peaked at 13 GiB and a Claude cloud session (4 CPUs, 15.7 GiB)
/// killed `self_host_native_walk_body` during the load; this gate alone
/// brought that test to 8.0 GiB there (9.7 GiB at 8 GiB of headroom).
/// It keeps the next large package from doing the same (#3046). On a
/// machine with 10 GiB to spare it never waits.
const LOAD_HEADROOM_BYTES: u64 = 10 << 30;

/// How often a waiting loader thread looks at free memory again.
const LOAD_RECHECK: Duration = Duration::from_millis(100);

/// Bytes of a `/proc/meminfo` "kB" figure.
const KIB: u64 = 1024;

/// Memory this process can still take: `MemAvailable`, or less when a
/// cgroup v2 limit is lower. `None` where neither can be read (not
/// Linux), which leaves the gate open.
pub fn available_memory() -> Option<u64> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok();
    let host = meminfo.as_deref().and_then(|m| {
        m.lines()
            .find_map(|l| l.strip_prefix("MemAvailable:"))
            .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            .map(|kb| kb * KIB)
    });
    let read = |f: &str| {
        std::fs::read_to_string(Path::new("/sys/fs/cgroup").join(f))
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
    };
    let cgroup = read("memory.max")
        .zip(read("memory.current"))
        .map(|(max, used)| max.saturating_sub(used));
    match (host, cgroup) {
        (Some(h), Some(c)) => Some(h.min(c)),
        (h, c) => h.or(c),
    }
}

/// Hands memory the allocator freed back to the system, so that
/// [`available_memory`] sees it once a large program's check is done
/// (glibc keeps freed pages in its per-thread arenas otherwise).
fn release_free_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: malloc_trim only returns free heap pages to the kernel.
        unsafe {
            malloc_trim(0);
        }
    }
}

/// `one` of every item of `items` that gives `Some`, on a few worker
/// threads, tagged with its index. A panic in `one` skips the item. A
/// worker starts an item only while [`LOAD_HEADROOM_BYTES`] are free or
/// no other item is loading, so a small machine loads the large packages
/// one at a time instead of running out of memory.
fn in_parallel<I: Sync, T: Send>(
    items: &[I],
    one: impl Fn(&I) -> Option<T> + Sync,
) -> Vec<(usize, T)> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Condvar, Mutex};
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(load_workers()));
    let next = AtomicUsize::new(0);
    let loading = Mutex::new(0usize);
    let done = Condvar::new();
    let admit = || {
        let mut active = loading.lock().unwrap();
        while *active > 0 && available_memory().is_some_and(|m| m < LOAD_HEADROOM_BYTES) {
            active = done.wait_timeout(active, LOAD_RECHECK).unwrap().0;
        }
        *active += 1;
    };
    let leave = || {
        release_free_memory();
        *loading.lock().unwrap() -= 1;
        done.notify_all();
    };
    std::thread::scope(|scope| {
        let (items, one, next, admit, leave) = (items, &one, &next, &admit, &leave);
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                std::thread::Builder::new()
                    .stack_size(LOAD_STACK_BYTES)
                    .spawn_scoped(scope, move || {
                        let mut out = vec![];
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(item) = items.get(i) else { break };
                            admit();
                            let got = quietly(|| {
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| one(item)))
                            });
                            leave();
                            if let Ok(Some(t)) = got {
                                out.push((i, t));
                            }
                        }
                        out
                    })
                    .unwrap()
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    })
}

/// Programs [`for_each_corpus_case`] checks ahead of the one its caller is
/// on, per worker thread. The package worlds are large: the whole corpus
/// held at once took over 13 GiB in self_host_run (#3050).
const CORPUS_AHEAD_PER_WORKER: usize = 2;

/// The program position of each [`corpus`] case, by case index, once a
/// stream has checked the whole corpus: later streams check only the
/// cases they keep.
static CORPUS_POSITIONS: OnceLock<Vec<usize>> = OnceLock::new();

/// `f(index, case)` of every [`corpus`] case in corpus order, `index`
/// being the case's index in [`corpus`].
#[allow(dead_code)]
pub fn for_each_corpus_case(f: impl FnMut(usize, Case)) {
    for_each_corpus_case_where(|_| true, f);
}

/// `f(index, case)` of the [`corpus`] cases whose index `keep` accepts, in
/// corpus order. Programs are checked at most a few ahead of `f`, which
/// owns each case, so only those worlds are alive at once rather than the
/// whole corpus. The first stream in a process checks every program, to
/// learn the indices; later ones check only the programs `keep` accepts.
///
/// Each program is checked on a thread of its own, which exits after it:
/// long-lived worker threads grew to over 12 GiB on a stream that holds a
/// few worlds at a time. A program starts under [`in_parallel`]'s memory
/// gate. One stream runs at a time in the process (libtest
/// runs a binary's tests on threads of one process), so two tests
/// streaming at once do not double the peak.
#[allow(dead_code)]
pub fn for_each_corpus_case_where(keep: impl Fn(usize) -> bool, f: impl FnMut(usize, Case)) {
    stream_cases(None, &CORPUS_POSITIONS, keep, f);
}

const MAIN_ENTRY: &str = "main";

/// Stream executable cases without typechecking library-only modules.
pub fn for_each_main_case(mut f: impl FnMut(Case)) {
    static MAIN_POSITIONS: OnceLock<Vec<usize>> = OnceLock::new();
    stream_cases(
        Some(|f| f.name == MAIN_ENTRY),
        &MAIN_POSITIONS,
        |_| true,
        |_, c| {
            if c.world.functions.contains_key(MAIN_ENTRY) {
                f(c);
            }
        },
    );
}

/// The evaluator can only invoke a pure, nullary main. Filter by the
/// declared signature before checking expensive compiler and CLI packages.
/// Recheck the resolved signature in the caller as usual.
pub fn for_each_runnable_case(mut f: impl FnMut(Case)) {
    static RUNNABLE_POSITIONS: OnceLock<Vec<usize>> = OnceLock::new();
    stream_cases(
        Some(|f| f.name == MAIN_ENTRY && runnable_signature(f)),
        &RUNNABLE_POSITIONS,
        |_| true,
        |_, c| f(c),
    );
}

pub fn runnable_signature(f: &Function) -> bool {
    f.params.is_empty() && f.effects.instances.is_empty() && f.effects.tail.is_none()
}

fn stream_cases(
    entry: Option<fn(&Function) -> bool>,
    cache: &OnceLock<Vec<usize>>,
    keep: impl Fn(usize) -> bool,
    mut f: impl FnMut(usize, Case),
) {
    static ONE_STREAM: Mutex<()> = Mutex::new(());
    let _one = ONE_STREAM.lock().unwrap_or_else(PoisonError::into_inner);
    let programs = corpus_programs();
    let known = cache.get();
    // (case index if known, program position) of each program to check.
    let jobs: Vec<(Option<usize>, usize)> = match known {
        Some(positions) => positions
            .iter()
            .enumerate()
            .filter(|(i, _)| keep(*i))
            .map(|(i, &p)| (Some(i), p))
            .collect(),
        None => (0..programs.len()).map(|p| (None, p)).collect(),
    };
    let mut positions = vec![];
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(load_workers()));
    let ahead = workers * CORPUS_AHEAD_PER_WORKER;
    std::thread::scope(|scope| {
        let (done, results) = std::sync::mpsc::channel();
        let mut checked: BTreeMap<usize, Option<Case>> = BTreeMap::new();
        let (mut next, mut running) = (0, 0);
        for (job, &(index, position)) in jobs.iter().enumerate() {
            let case = loop {
                // As [`in_parallel`]: another program starts only while
                // [`LOAD_HEADROOM_BYTES`] are free or none is loading.
                while running < workers
                    && next < jobs.len()
                    && next < job + ahead
                    && (running == 0 || available_memory().is_none_or(|m| m >= LOAD_HEADROOM_BYTES))
                {
                    let (j, done) = (next, done.clone());
                    let (p, package) = &programs[jobs[j].1];
                    std::thread::Builder::new()
                        .stack_size(LOAD_STACK_BYTES)
                        .spawn_scoped(scope, move || {
                            let case = quietly(|| {
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    check_case(p, *package, entry)
                                }))
                            })
                            .ok()
                            .flatten();
                            release_free_memory();
                            // The receiver is gone only if `f` panicked.
                            let _ = done.send((j, case));
                        })
                        .unwrap();
                    next += 1;
                    running += 1;
                }
                if let Some(case) = checked.remove(&job) {
                    break case;
                }
                let (j, case) = results.recv().expect("a corpus check thread ended");
                running -= 1;
                checked.insert(j, case);
            };
            let Some(case) = case else {
                continue;
            };
            let index = index.unwrap_or(positions.len());
            if known.is_none() {
                positions.push(position);
            }
            if keep(index) {
                f(index, case);
            }
        }
    });
    if known.is_none() {
        let _ = cache.set(positions);
    }
}

/// The [`corpus`] cases whose index `keep` accepts, in corpus order,
/// owned: a sample of the corpus without the rest of its worlds.
#[allow(dead_code)]
pub fn corpus_cases_where(keep: impl Fn(usize) -> bool) -> Vec<Case> {
    let mut out = vec![];
    for_each_corpus_case_where(keep, |_, c| out.push(c));
    out
}

/// The name and parsed module of every [`corpus`] case, in corpus order,
/// for a test that reads no checked world. The modules stay for the life of
/// the process; the worlds, most of the corpus's memory, do not (#6587).
#[allow(dead_code)]
pub fn corpus_modules() -> &'static [(String, vesper::ast::Module)] {
    static MODULES: OnceLock<Vec<(String, vesper::ast::Module)>> = OnceLock::new();
    MODULES.get_or_init(|| {
        let mut out = vec![];
        for_each_corpus_case(|_, c| out.push((c.name, c.module)));
        out
    })
}

/// Every type a world mentions, each once (by `Debug` text), in a fixed
/// order: ADT self types and field types, function signatures, then the
/// expression types.
pub fn world_types(w: &World) -> Vec<Type> {
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    let mut add = |t: &Type, out: &mut Vec<Type>| {
        if seen.insert(format!("{t:?}")) {
            out.push(t.clone());
        }
    };
    for a in w.adts.values() {
        add(
            &Type::Named(
                a.name.clone(),
                a.generics.iter().map(|g| Type::named(&g.name)).collect(),
            ),
            &mut out,
        );
        for v in &a.variants {
            for f in &v.fields {
                add(&f.ty, &mut out);
            }
        }
    }
    for f in w.functions.values() {
        for p in &f.params {
            add(&p.ty, &mut out);
        }
        add(&f.result, &mut out);
    }
    for t in w.types.values() {
        add(t, &mut out);
    }
    out
}

// ------------------------------------------------------------------ digests

pub const SEED: u64 = 14695981039346656037;

/// FNV-1a over one word: the fold every digest uses, matched bit for bit by
/// `fold` in `packages/vesper-check-data/src/util.ves`.
pub fn fold(h: u64, x: u64) -> u64 {
    (h ^ x).wrapping_mul(1099511628211)
}

/// The bytes of `b` then 255 (`fold_bytes` in util.ves).
pub fn fold_bytes(h: u64, b: &[u8]) -> u64 {
    let mut x = h;
    for c in b {
        x = fold(x, *c as u64);
    }
    fold(x, 255)
}

/// The digest of a diagnostic: code, message, span, related labels and help
/// (`Diags::digest_row` in diag.ves).
pub fn diag_digest(h0: u64, d: &vesper::ast::Diagnostic) -> u64 {
    let mut h = fold_bytes(h0, d.code.as_bytes());
    h = fold_bytes(h, d.message.as_bytes());
    h = fold(fold(h, d.span.start as u64), d.span.end as u64);
    h = fold(h, d.related.len() as u64);
    for l in &d.related {
        h = fold(fold(h, l.span.start as u64), l.span.end as u64);
        h = fold_bytes(h, l.message.as_bytes());
    }
    fold_bytes(h, d.help.as_deref().unwrap_or("").as_bytes())
}

// ------------------------------------------------------------------ encoder

/// The input encoder. Names and types are interned as they are first
/// written, types in post-order (a type's parts before it), so the decoder
/// rebuilds the arena in one pass. [`Enc::finish`] lays out the sections
/// `read_ctx` reads: names, types, the world, then the task's words.
#[derive(Default)]
pub struct Enc {
    pub names: BTreeMap<String, u64>,
    pub name_list: Vec<String>,
    pub types: BTreeMap<String, u64>,
    pub type_words: Vec<u64>,
    pub type_count: u64,
}

pub fn mode_word(m: Mode) -> u64 {
    match m {
        Mode::Copy => 0,
        Mode::Affine => 1,
        Mode::Linear => 2,
    }
}

pub fn pass_word(p: Pass) -> u64 {
    match p {
        Pass::In => 0,
        Pass::Inout => 1,
        Pass::Sink => 2,
        Pass::Escrow => Pass::ESCROW_WIRE_TAG as _,
        Pass::Out => Pass::OUT_WIRE_TAG as _,
    }
}

impl Enc {
    /// The index of name `s`.
    pub fn name(&mut self, s: &str) -> u64 {
        if let Some(i) = self.names.get(s) {
            return *i;
        }
        let i = self.name_list.len() as u64;
        self.names.insert(s.into(), i);
        self.name_list.push(s.into());
        i
    }

    /// 0 for `None`, else the name's index + 1.
    pub fn opt_name(&mut self, s: &Option<String>) -> u64 {
        s.as_ref().map_or(0, |s| self.name(s) + 1)
    }

    fn row(&mut self, e: &Effects, out: &mut Vec<u64>) {
        let mut words = vec![e.instances.len() as u64];
        for i in &e.instances {
            let args: Vec<u64> = i.args.iter().map(|t| self.ty(t)).collect();
            words.push(self.opt_name(&i.label));
            words.push(self.name(&i.name));
            words.push(args.len() as u64);
            words.extend(args);
        }
        words.push(self.opt_name(&e.tail));
        out.extend(words);
    }

    /// The index of type `t` (its parts are written first).
    pub fn ty(&mut self, t: &Type) -> u64 {
        let key = format!("{t:?}");
        if let Some(i) = self.types.get(&key) {
            return *i;
        }
        let mut words = vec![];
        match t {
            Type::IntLiteral(n) => {
                // Until i128 lands (SH2 lane 2), a sign and a 64-bit magnitude.
                assert!(
                    n.unsigned_abs() <= u64::MAX as u128,
                    "literal {n} exceeds 64 bits"
                );
                words.extend([0, (*n < 0) as u64, n.unsigned_abs() as u64]);
            }
            Type::Named(n, a) => {
                let args: Vec<u64> = a.iter().map(|t| self.ty(t)).collect();
                words.extend([1, self.name(n), args.len() as u64]);
                words.extend(args);
            }
            Type::Tuple(a) => {
                let args: Vec<u64> = a.iter().map(|t| self.ty(t)).collect();
                words.extend([2, args.len() as u64]);
                words.extend(args);
            }
            Type::Function {
                params,
                result,
                effects,
                mode,
            } => {
                let ps: Vec<(u64, u64)> = params
                    .iter()
                    .map(|(p, t)| (pass_word(*p), self.ty(t)))
                    .collect();
                let r = self.ty(result);
                words.extend([3, ps.len() as u64]);
                for (p, t) in ps {
                    words.extend([p, t]);
                }
                words.push(r);
                self.row(effects, &mut words);
                words.push(mode_word(*mode));
            }
            Type::Row(e) => {
                words.push(4);
                self.row(e, &mut words);
            }
            Type::Infer | Type::PartITerm(_) => words.push(5),
        }
        let i = self.type_count;
        self.type_count += 1;
        self.types.insert(key, i);
        self.type_words.extend(words);
        i
    }

    fn spans(out: &mut Vec<u64>, spans: &BTreeSet<(usize, usize)>) {
        out.push(spans.len() as u64);
        for (a, b) in spans {
            out.extend([*a as u64, *b as u64]);
        }
    }

    /// The world section: `fip::active`, the ADT table, the effect
    /// declarations, the expression types and the partial and overflowing
    /// operations (`read_world` in input.ves).
    pub fn world(&mut self, w: &World) -> Vec<u64> {
        let mut out = vec![vesper::fip::active(w) as u64, w.adts.len() as u64];
        for a in w.adts.values() {
            out.push(self.name(&a.name));
            out.push(mode_word(a.mode));
            out.push(a.generics.len() as u64);
            for g in &a.generics {
                out.push(self.name(&g.name));
                out.push(mode_word(g.bound));
                out.push(g.row as u64);
            }
            out.push(a.is_enum as u64);
            out.push(a.tile_width.map_or(0, |x| x as u64 + 1));
            out.push((a.span == (0..0)) as u64);
            out.push(a.variants.len() as u64);
            for v in &a.variants {
                out.push(self.name(&v.name));
                out.push(v.named as u64);
                out.push(v.fields.len() as u64);
                for f in &v.fields {
                    out.push(self.name(&f.name));
                    out.push(self.ty(&f.ty));
                    out.push(f.modality.map_or(0, |m| mode_word(m) + 1));
                }
            }
        }
        out.push(w.effects.len() as u64);
        for (name, d) in &w.effects {
            out.push(self.name(name));
            out.push(d.linear as u64);
        }
        out.push(w.types.len() as u64);
        for ((a, b), t) in &w.types {
            out.extend([a as u64, b as u64]);
            out.push(self.ty(t));
        }
        Self::spans(&mut out, &w.partial_ops);
        Self::spans(&mut out, &w.overflow_ops);
        out
    }

    /// The whole input: names, types, the world section, then `tail`.
    pub fn finish(&self, world: &[u64], tail: &[u64]) -> Vec<u8> {
        let mut out: Vec<u8> =
            Vec::with_capacity(8 * (world.len() + tail.len() + self.type_words.len()));
        let put = |out: &mut Vec<u8>, x: u64| out.extend(x.to_le_bytes());
        put(&mut out, self.name_list.len() as u64);
        for n in &self.name_list {
            put(&mut out, n.len() as u64);
            out.extend(n.as_bytes());
            while !out.len().is_multiple_of(8) {
                out.push(0);
            }
        }
        put(&mut out, self.type_count);
        for x in &self.type_words {
            put(&mut out, *x);
        }
        for x in world {
            put(&mut out, *x);
        }
        for x in tail {
            put(&mut out, *x);
        }
        out
    }
}

/// Encodes `world` and a task whose words `task` writes (it may intern more
/// names and types through the encoder).
pub fn encode(world: &World, task: impl FnOnce(&mut Enc, &mut Vec<u64>)) -> Vec<u8> {
    let mut e = Enc::default();
    let w = e.world(world);
    let mut tail = vec![];
    task(&mut e, &mut tail);
    e.finish(&w, &tail)
}

// ------------------------------------------------------------------ packages

/// A checked Loom package whose entries the harness calls.
pub struct Package {
    pub world: World,
}

impl Package {
    /// Loads and checks the package at `dir` (repository-relative).
    pub fn load(dir: &str) -> Self {
        let assembled = packages::load(&repo().join(dir)).unwrap();
        assert!(
            assembled.ok(),
            "{:?} {:?}",
            assembled.diagnostics,
            assembled.manifest_errors
        );
        // A package whose dependencies bind `.vsys` libraries checks with
        // their imports; its entries must not reach a foreign call.
        let checked = if assembled.vsys.is_empty() {
            check::check(&assembled.module)
        } else {
            let imports = assembled.imports(None).unwrap();
            ffi_lowering::check_module(&assembled.module, &imports)
                .unwrap_or_else(|e| panic!("{e}"))
                .checked
        };
        let shown: Vec<_> = checked
            .diagnostics
            .iter()
            .map(|d| assembled.sources.localize(d))
            .collect();
        let files: std::collections::BTreeSet<_> = shown
            .iter()
            .filter_map(|d| d.file)
            .map(|i| assembled.sources.files[i].display.clone())
            .collect();
        assert!(
            checked.diagnostics.is_empty(),
            "{dir}: diagnostics in {files:?}: {:?}",
            shown.iter().take(8).collect::<Vec<_>>()
        );
        Self {
            world: checked.world,
        }
    }

    /// The JIT entry `name`, which takes one `in Str`.
    pub fn entry(&self, name: &str, optimize: bool) -> Entry {
        Entry(
            native::WordFunction::compile(&self.world, name, optimize)
                .unwrap_or_else(|e| panic!("{name}: {e}")),
        )
    }
}

/// `@vesper/check-data`, checked once per test binary.
pub fn check_data() -> &'static Package {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    PACKAGE.get_or_init(|| Package::load("packages/vesper-check-data"))
}

/// A compiled entry that takes one `in Str`.
pub struct Entry(pub native::WordFunction);

impl Entry {
    /// Calls the entry on `input` and returns its word (a digest, a count).
    pub fn word(&self, input: &[u8]) -> u64 {
        let words = [input.len() as u64, 0, input.as_ptr() as u64];
        // SAFETY: the entry takes one `in Str`, passed as the address of its
        // three words `{len, 0, data}`, which live across the call, as does
        // `input`.
        unsafe { self.0.call(&[words.as_ptr() as u64]) }.unwrap()
    }

    /// Calls an entry returning `ChunkSeq[u64]`, copies and frees it.
    pub fn words(&self, input: &[u8]) -> Vec<u64> {
        take_words(self.word(input))
    }

    /// Calls an entry returning `pack_text`'s packing (lib.ves).
    pub fn text(&self, input: &[u8]) -> String {
        unpack_text(&self.words(input))
    }
}

/// Reads and frees a returned `ChunkSeq[u64]` (header `{len, cap, data}`).
pub fn take_words(handle: u64) -> Vec<u64> {
    // SAFETY: `handle` is a live sequence header the entry returned, whose
    // `data` holds `len` packed u64 elements.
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

/// The text of `pack_text`: a byte length, then the bytes eight per word.
pub fn unpack_text(words: &[u64]) -> String {
    let len = words[0] as usize;
    let mut bytes = Vec::with_capacity(len + 8);
    for w in &words[1..] {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    bytes.truncate(len);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The first differing line of two texts, with its number.
pub fn first_difference(rust: &str, vesper: &str) -> Option<String> {
    let r: Vec<&str> = rust.lines().collect();
    let v: Vec<&str> = vesper.lines().collect();
    for i in 0..r.len().max(v.len()) {
        let (a, b) = (r.get(i).copied(), v.get(i).copied());
        if a != b {
            return Some(format!(
                "line {}:\n  rust:   {}\n  vesper: {}",
                i + 1,
                a.unwrap_or("<end>"),
                b.unwrap_or("<end>")
            ));
        }
    }
    None
}

/// Runs `vesper` and `rust` (each producing a text) on every corpus case
/// and returns how many differ, printing the first few differences.
pub fn differential(
    label: &str,
    mut rust: impl FnMut(&Case) -> String,
    mut vesper: impl FnMut(&Case) -> String,
) -> usize {
    let corpus = corpus();
    let mut bad = 0;
    let mut lines = 0;
    for c in corpus {
        let r = rust(c);
        let v = vesper(c);
        lines += r.lines().count();
        if let Some(d) = first_difference(&r, &v) {
            bad += 1;
            if bad <= 5 {
                eprintln!("{label}: {} differs at {d}", c.name);
            }
        }
    }
    eprintln!(
        "{label}: {bad} of {} worlds differ ({lines} lines)",
        corpus.len()
    );
    bad
}

/// [`differential`] over a stream of the corpus (one world alive at a time,
/// [`for_each_corpus_case`]) instead of the whole of [`corpus`], which held
/// every checked world for the life of the process (#6587).
#[allow(dead_code)]
pub fn differential_streamed(
    label: &str,
    mut rust: impl FnMut(&Case) -> String,
    mut vesper: impl FnMut(&Case) -> String,
) -> usize {
    let (mut bad, mut lines, mut worlds) = (0, 0, 0);
    for_each_corpus_case(|_, c| {
        worlds += 1;
        let r = rust(&c);
        let v = vesper(&c);
        lines += r.lines().count();
        if let Some(d) = first_difference(&r, &v) {
            bad += 1;
            if bad <= 5 {
                eprintln!("{label}: {} differs at {d}", c.name);
            }
        }
    });
    eprintln!("{label}: {bad} of {worlds} worlds differ ({lines} lines)");
    bad
}

// ------------------------------------------------------------------ mutants

/// The census's IR mutants: copies of a lowered program that make the IR
/// checker's diagnostics fire (the clean corpus produces none). `m` is 1 to
/// 5: an `In` read made `Sink`, `Sink` made `Inout`, binds made wildcards,
/// tokens dropped, call arguments sunk with an early return.
pub fn ir_mutant(p: &vesper::ir::Program, m: usize) -> vesper::ir::Program {
    use vesper::ast::PatternKind;
    use vesper::ir::{Op, Terminator};
    let mut p = p.clone();
    for f in p.functions.values_mut() {
        let first = f
            .blocks
            .first()
            .and_then(|b| b.instructions.first())
            .map(|i| i.dest);
        for (bi, b) in f.blocks.iter_mut().enumerate() {
            for (k, i) in b.instructions.iter_mut().enumerate() {
                match (m, &mut i.op) {
                    (1, Op::Read { pass, .. }) if *pass == Pass::In => *pass = Pass::Sink,
                    (2, Op::Read { pass, .. }) if *pass == Pass::Sink => *pass = Pass::Inout,
                    (3, Op::Bind { pattern, .. }) => pattern.kind = PatternKind::Wild,
                    (4, _) if (k + bi) % 7 == 3 => i.token = None,
                    (5, Op::Call { args, .. }) => {
                        for a in args.iter_mut() {
                            a.pass = Pass::Sink;
                        }
                    }
                    _ => {}
                }
            }
            if m == 5
                && let (Terminator::Return(v), Some(x)) = (&mut b.terminator, first)
            {
                *v = x;
            }
            if m == 4 && bi % 3 == 1 {
                b.incoming_tokens.reverse();
                b.outgoing_token = b.outgoing_token.wrapping_add(1);
            }
        }
    }
    p
}

pub const IR_MUTANTS: usize = 5;

/// A corpus world with its lowered (possibly mutated) IR program.
pub struct IrCase<'a> {
    pub name: String,
    pub world: &'a World,
    pub program: vesper::ir::Program,
}

/// Each corpus world's IR, followed by `CHECK_HARNESS_MUTANTS` (0 to 5,
/// default `mutants`) of its mutants.
pub fn ir_cases(mutants: usize) -> Vec<IrCase<'static>> {
    ir_cases_where(mutants, |_| true)
}

/// [`ir_cases`] for only the corpus worlds whose index `keep` accepts.
/// The whole corpus's programs and mutants take over 14 GiB (#1913), so a
/// test that samples worlds lowers only those.
pub fn ir_cases_where(mutants: usize, keep: impl Fn(usize) -> bool) -> Vec<IrCase<'static>> {
    let all = corpus();
    let cases: Vec<&'static Case> = (0..all.len())
        .filter(|&i| keep(i))
        .map(|i| &all[i])
        .collect();
    ir_cases_of(&cases, mutants)
}

/// [`ir_cases`] of `cases`, which need not be [`corpus`]'s: a test that
/// streams the corpus ([`corpus_cases_where`]) lowers the worlds it keeps.
#[allow(dead_code)]
pub fn ir_cases_of<'a>(cases: &[&'a Case], mutants: usize) -> Vec<IrCase<'a>> {
    let mutants = env_usize("CHECK_HARNESS_MUTANTS", mutants).min(IR_MUTANTS);
    // Lower on a few worker threads (#1519), keeping corpus order.
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let mut lowered: Vec<(usize, vesper::ir::Program)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|w| {
                std::thread::Builder::new()
                    .stack_size(256 << 20)
                    .spawn_scoped(scope, move || {
                        (w..cases.len())
                            .step_by(workers)
                            .map(|i| (i, vesper::ir::lower_world(&cases[i].world)))
                            .collect::<Vec<_>>()
                    })
                    .unwrap()
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    lowered.sort_by_key(|(i, _)| *i);
    let mut out = vec![];
    for (c, (_, program)) in cases.iter().zip(lowered) {
        for m in 1..=mutants {
            out.push(IrCase {
                name: format!("{}#m{m}", c.name),
                world: &c.world,
                program: ir_mutant(&program, m),
            });
        }
        out.push(IrCase {
            name: c.name.clone(),
            world: &c.world,
            program,
        });
    }
    out
}

// ------------------------------------------------------------------ timing

/// ABBA timing, best of six runs per side; returns (rust, vesper). Wall
/// clock on the cloud hosts moves by up to 30% between runs.
///
/// With `FLIP_GATE` set, it is the flip gate's harness instead (#2207):
/// one warm-up of each side, then `FLIP_GATE_EPOCHS` rounds
/// of rust, vesper, vesper, rust, printed as
/// `flip-gate pairs <workload> <rust_ns>:<vesper_ns> ...` for
/// `aspect ci flip-gate`. The workload is [`gate_workload`] of `label`.
/// It returns the median round's two sides.
pub fn abba(
    label: &str,
    rust: &mut dyn FnMut() -> Duration,
    vesper: &mut dyn FnMut() -> Duration,
) -> (Duration, Duration) {
    if flip_gate::on() {
        return gate_pairs(&gate_workload(label), rust, vesper);
    }
    let mut rs = vec![];
    let mut vs = vec![];
    for _ in 0..3 {
        rs.push(rust());
        vs.push(vesper());
        vs.push(vesper());
        rs.push(rust());
    }
    let r = *rs.iter().min().unwrap();
    let v = *vs.iter().min().unwrap();
    eprintln!(
        "ABBA {label}: rust {r:?} vesper {v:?} ratio {:.2}",
        v.as_secs_f64() / r.as_secs_f64()
    );
    (r, v)
}

/// The flip-gate workload name of an [`abba`] label: lower case, every run
/// of other characters than letters and digits one `-`, e.g.
/// `"fip check (corpus)"` is `fip-check-corpus`.
pub fn gate_workload(label: &str) -> String {
    let mut out = String::new();
    for c in label.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// The flip gate's ABBA rounds of [`abba`] under `FLIP_GATE`: the median
/// round's two sides, halved.
fn gate_pairs(
    workload: &str,
    rust: &mut dyn FnMut() -> Duration,
    vesper: &mut dyn FnMut() -> Duration,
) -> (Duration, Duration) {
    let mut rounds = flip_gate::pairs(workload, rust, vesper);
    rounds.sort_by(|a, b| {
        (a.1.as_secs_f64() / a.0.as_secs_f64()).total_cmp(&(b.1.as_secs_f64() / b.0.as_secs_f64()))
    });
    let (r, v) = rounds[rounds.len() / 2];
    eprintln!(
        "flip gate {workload}: {} rounds, median round rust {r:?} vesper {v:?} ratio {:.2}",
        rounds.len(),
        v.as_secs_f64() / r.as_secs_f64()
    );
    (r / 2, v / 2)
}

/// ABBA timing for the flip gate: `rounds` paired rounds (rust, vesper,
/// vesper, rust), each round's ratio the sum of its two Vesper times over
/// its two Rust times. Prints and returns the median ratio and the 95%
/// confidence interval of the geometric mean ratio (Student's t over the
/// log ratios).
pub fn abba_ci(
    label: &str,
    rounds: usize,
    rust: &mut dyn FnMut() -> Duration,
    vesper: &mut dyn FnMut() -> Duration,
) -> (f64, f64, f64) {
    // warm both sides once
    rust();
    vesper();
    let mut ratios = vec![];
    for _ in 0..rounds {
        let r1 = rust();
        let v1 = vesper();
        let v2 = vesper();
        let r2 = rust();
        ratios.push((v1 + v2).as_secs_f64() / (r1 + r2).as_secs_f64());
    }
    let logs: Vec<f64> = ratios.iter().map(|r| r.ln()).collect();
    let n = logs.len() as f64;
    let mean = logs.iter().sum::<f64>() / n;
    let var = logs.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / (n - 1.0);
    // two-sided 97.5% t quantiles by degrees of freedom; 1.96 beyond 30
    let t = match rounds - 1 {
        0..=4 => 2.776,
        5..=9 => 2.262,
        10..=14 => 2.145,
        15..=19 => 2.093,
        20..=29 => 2.045,
        _ => 1.96,
    };
    let half = t * (var / n).sqrt();
    let (lo, hi) = ((mean - half).exp(), (mean + half).exp());
    ratios.sort_by(f64::total_cmp);
    let median = ratios[ratios.len() / 2];
    eprintln!("ABBA-CI {label}: {rounds} rounds, median {median:.3}x, 95% CI {lo:.3}x..{hi:.3}x");
    (median, lo, hi)
}

/// The wall time of `f`.
pub fn time(f: impl FnOnce()) -> Duration {
    let t = Instant::now();
    f();
    t.elapsed()
}

/// Whether the ignored tests should time (`CHECK_HARNESS_SPEED` set).
pub fn speed() -> bool {
    std::env::var_os("CHECK_HARNESS_SPEED").is_some()
}
