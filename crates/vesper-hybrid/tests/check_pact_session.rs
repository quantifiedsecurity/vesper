//! The Pact session swap (SH2 lane 13 part 2b, #1185) end to end: every
//! repository `.ves` source that reaches the trait frontend, checked by
//! `pact_frontend::check_package` with the Pact session answered by the
//! linked Vesper module (`modules/pact`, what the hybrid runs) and by Rust,
//! as `check_module` runs it (`FrontendOptions::checked_only`).
//! The swap replaces the declaration pass, the frontend's collection and
//! `build_session`, then answers every solve and mono check of the
//! elaboration, so only a whole `check_package` times it (#2684). The
//! table below is the hybrid's own (`src/swap/pact.rs`) behind a switch:
//! a closed switch declines, and Rust opens the session.
#[rustfmt::skip]
#[allow(clippy::all, dead_code)]
#[path = "../port/pact.rs"]
mod pact_binding;

#[path = "../../../tests/common/check_words.rs"]
mod check_words;

#[path = "../../../tests/common/pact_words.rs"]
mod pact_words;

#[path = "../../../tests/common/flip_gate.rs"]
mod flip_gate;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use vesper::ast::Module;
use vesper::pact_frontend::{
    self, MonoCheckOutcome, MonoInstancePlan, PactOpenResult, PactQuery, PactSessionTable,
    VesperPactSession,
};

/// Whether the installed table answers (else it declines to Rust).
static VESPER: AtomicBool = AtomicBool::new(false);
/// Modules monomorphized from a Vesper instance plan with at least one
/// instance (#1185).
static PLANNED: AtomicU64 = AtomicU64::new(0);

struct Session {
    inner: std::sync::Mutex<pact_binding::vesper__check_2pact__session__PactSession>,
    revision: String,
}

impl VesperPactSession for Session {
    fn revision(&self) -> &str {
        &self.revision
    }

    fn solve(&self, q: &PactQuery<'_>) -> Result<(usize, String), (u8, String)> {
        let sq = pact_words::SessionQuery {
            env_params: q.env_params,
            assumptions: q.assumptions,
            scopes: q.scopes,
            infer: q.infer,
            goal: q.goal.clone(),
        };
        let qbytes = pact_words::encode_session_query(&sq);
        let words = {
            let mut sess = self.inner.lock().expect("pact session mutex");
            pact_binding::pact_session_solve(&mut sess, &qbytes)
        };
        pact_words::decode_solve_words(&words)
    }

    fn mono_check(
        &self,
        input: &MonoCheckOutcome,
    ) -> Option<Result<Vec<bool>, Vec<vesper::ast::Diagnostic>>> {
        let bytes = pact_words::encode_mono_body(input, &[]);
        let words = {
            let mut sess = self.inner.lock().expect("pact session mutex");
            pact_binding::pact_session_mono_check(&mut sess, &bytes)
        };
        let (_session_diags, ok, bounded, errors) = pact_words::decode_mono_check(&words);
        if !ok {
            return None;
        }
        if errors.is_empty() {
            Some(Ok(bounded))
        } else {
            Some(Err(errors))
        }
    }

    fn mono_plan(&self, input: &MonoCheckOutcome) -> Option<MonoInstancePlan> {
        let has_dyn: Vec<u64> = input.funcs.iter().map(|f| u64::from(f.has_dyn)).collect();
        let bytes = pact_words::encode_mono_body(input, &has_dyn);
        let words = {
            let mut sess = self.inner.lock().expect("pact session mutex");
            pact_binding::pact_session_mono_instances(&mut sess, &bytes)
        };
        let plan = pact_words::decode_mono_instances(&words);
        if plan.as_ref().is_some_and(|p| !p.instances.is_empty()) {
            PLANNED.fetch_add(1, Relaxed);
        }
        plan
    }
}

const TABLE: PactSessionTable = PactSessionTable {
    open: |module, base_world, identity, solver, fingerprint| {
        if !VESPER.load(Relaxed) {
            return None;
        }
        // Rust's own limits when the caller sets none.
        let s = solver.unwrap_or_default();
        let (max_depth, max_steps, max_fix) = (
            s.max_depth as u64,
            s.max_steps,
            s.max_fixpoint_iterations as u64,
        );
        let prelude = pact_frontend::prelude_world();
        let input = pact_words::session_input(
            module,
            base_world,
            &prelude,
            &identity.name,
            &identity.version,
            max_depth,
            max_steps,
            max_fix,
            fingerprint,
        )?;
        let sess = pact_binding::pact_session_open(&input);
        Some(if pact_binding::pact_session_is_ok(&sess) {
            let rev_words = pact_binding::pact_session_revision(&sess);
            let revision = check_words::Words::new(&rev_words).text();
            PactOpenResult::Open(Box::new(Session {
                inner: std::sync::Mutex::new(sess),
                revision,
            }))
        } else {
            let diag_words = pact_binding::pact_session_take_diagnostics(&sess);
            PactOpenResult::Diagnostics(pact_words::decode_session_words(&diag_words))
        })
    },
};

fn install() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        assert!(
            pact_frontend::install_pact_session(TABLE).is_ok(),
            "a Pact session table was already installed"
        );
    });
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

/// Every `.ves` file of the repository, sorted.
fn repository_sources() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name();
            let name = name.to_string_lossy();
            if p.is_dir() {
                if !matches!(&*name, "target" | ".git" | "node_modules" | "bazel-out")
                    && !name.starts_with("bazel-")
                {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "ves") {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    walk(&repository(), &mut out);
    out.sort();
    out
}

/// The repository sources that parse and that `check_module` sends to the
/// trait frontend (`check_package`), by path.
fn modules() -> Vec<(String, Module)> {
    repository_sources()
        .into_iter()
        .filter_map(|p| {
            let src = std::fs::read_to_string(&p).ok()?;
            let parsed = vesper::parser::parse(&src);
            if !parsed.diagnostics.is_empty() {
                return None;
            }
            let m = parsed.module;
            let frontend = pact_frontend::has_frontend_syntax(&m)
                || pact_frontend::builtin_traits_wanted(&m)
                || vesper::dyn_fn::uses_fn_objects(&m);
            frontend.then(|| (p.display().to_string(), m))
        })
        .collect()
}

/// `check_package` as `check_module` runs it (`checked_only`, the only
/// path the session swap answers): the checked world or its diagnostics.
fn check(m: &Module) -> pact_frontend::FrontendChecked {
    let options = pact_frontend::FrontendOptions {
        checked_only: true,
        ..Default::default()
    };
    pact_frontend::check_package_with(m, &pact_frontend::default_identity(), &options)
}

/// What the session decides of `check`'s answer: the checked world or its
/// diagnostics and whether a session opened. The revision is the Vesper
/// session's own digest of its tables (`compute_revision` in
/// @vesper/check-pact: stable across reformatting, changed by any
/// declaration edit), not Rust's, so it is written as a placeholder
/// wherever the world carries it.
fn answer(m: &Module) -> String {
    let r = check(m);
    let text = format!("{:?}", r.checked);
    match &r.revision {
        Some(rev) => format!("session\n{}", text.replace(&rev.0, "<revision>")),
        None => format!("no session\n{text}"),
    }
}

fn with_large_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn check_package_matches_rust_through_the_session_swap() {
    with_large_stack(|| {
        install();
        let modules = modules();
        let mut bad = 0;
        for (name, m) in &modules {
            VESPER.store(false, Relaxed);
            let rust = answer(m);
            VESPER.store(true, Relaxed);
            let vesper = answer(m);
            VESPER.store(false, Relaxed);
            if rust != vesper {
                bad += 1;
                if bad <= 8 {
                    // The first field that differs, with a little context.
                    let r: Vec<&str> = rust.split([',', '\n']).collect();
                    let v: Vec<&str> = vesper.split([',', '\n']).collect();
                    let k = r.iter().zip(&v).take_while(|(a, b)| a == b).count();
                    let at = |xs: &[&str]| xs[k.saturating_sub(4)..(k + 8).min(xs.len())].join(",");
                    eprintln!("{name}:\n  rust   {}\n  vesper {}", at(&r), at(&v));
                }
            }
        }
        let planned = PLANNED.load(Relaxed);
        eprintln!(
            "check_package: {bad} of {} frontend modules differ through the session swap \
             ({planned} instantiated from a Vesper plan)",
            modules.len()
        );
        assert!(!modules.is_empty());
        assert_eq!(bad, 0);
        assert!(planned > 0, "no module was instantiated from a Vesper plan");
    });
}

fn time(f: impl FnOnce()) -> Duration {
    let t = Instant::now();
    f();
    t.elapsed()
}

/// `check_package` over the frontend modules, Rust against the session
/// swap: the flip gate's workload (scripts/ci/flip-gate/pact-session.json).
#[test]
#[ignore]
fn session_swap_speed() {
    with_large_stack(|| {
        install();
        let modules = modules();
        let run = |vesper: bool| {
            VESPER.store(vesper, Relaxed);
            let d = time(|| {
                for (_, m) in &modules {
                    std::hint::black_box(check(m).checked.diagnostics.len());
                }
            });
            VESPER.store(false, Relaxed);
            d
        };
        eprintln!("{} frontend modules", modules.len());
        if flip_gate::on() {
            flip_gate::pairs("check-package-session", &mut || run(false), &mut || {
                run(true)
            });
            return;
        }
        let (r, v) = (run(false), run(true));
        eprintln!("check_package: rust {r:?}, vesper session {v:?}");
    });
}
