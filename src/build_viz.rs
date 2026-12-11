use std::{
    cell::RefCell,
    env,
    io::{self, IsTerminal, Write},
    sync::{Arc, Mutex, OnceLock},
};
use vesper::{
    check, parser,
    runtime::{Runtime, Value},
};

const UI_ENV: &str = "VESPER_BUILD_UI";
const RENDERER: &str = include_str!("../packages/vesper-build-viz/src/lib.ves");
const PALETTE: &str = include_str!("../packages/vesper-chroma-kit/src/palette.ves");
const DEFAULT_COLUMNS: usize = 88;
pub const INVALID_UI: &str = "--ui requires auto, live, ansi, or simple";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(u64)]
enum Mode {
    #[default]
    Silent,
    Stencil,
    Stream,
    Live,
}

#[derive(Clone, Copy)]
#[repr(u64)]
pub enum Phase {
    Graph = 1,
    Parse,
    Check,
    Export,
    Optimize,
    Codegen,
    Verify,
    Link,
}

const START: u64 = 0;
const COMPLETE: u64 = 9;
const FAILED: u64 = 10;
const NO_OPTIMIZATION: u64 = 11;
const WORD_BITS: u32 = 64;

static RENDER_WORLD: OnceLock<Option<check::World>> = OnceLock::new();

thread_local! {
    static RENDER_RUNTIME: RefCell<Option<Runtime<'static>>> = RefCell::new(
        RENDER_WORLD.get_or_init(renderer_world).as_ref().map(|world| {
            let mut runtime = Runtime::new(world);
            runtime.optimize = false;
            runtime
        })
    );
}

fn renderer_world() -> Option<check::World> {
    // The evaluator reads the same renderer as the shipped CLI. Supply the
    // Chroma constants directly because this source has no package loader.
    let (_, renderer) = RENDERER.split_once("};\n")?;
    let mut source = PALETTE
        .lines()
        .filter(|line| line.starts_with("pub const DUSK_") || line.starts_with("pub const DAWN_"))
        .collect::<Vec<_>>()
        .join("\n");
    source.push_str(renderer);
    let parsed = parser::parse(&source);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let checked = check::check(&parsed.module);
    checked.diagnostics.is_empty().then_some(checked.world)
}

#[derive(Default)]
pub struct BuildUi {
    presenter: Presenter,
    #[cfg(unix)]
    _interrupt: Option<interrupt::Cleanup>,
}

#[derive(Clone, Default)]
struct Presenter {
    mode: Mode,
    dawn: bool,
    color_depth: ColorDepth,
    hud: Arc<Mutex<HudState>>,
}

#[derive(Default)]
struct HudState {
    columns: usize,
    rows: u64,
    seen: u64,
    latest: u64,
    exports: bool,
    details: String,
    last: String,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(u64)]
enum ColorDepth {
    Basic,
    Indexed,
    #[default]
    TrueColor,
}

impl BuildUi {
    pub fn new(cli: Option<&str>, json: bool) -> Self {
        let configured = env::var(UI_ENV).unwrap_or_default();
        let term = env::var("TERM").unwrap_or_default();
        let stderr_tty = io::stderr().is_terminal();
        let mode = if json || cli == Some("simple") || configured == "simple" {
            Mode::Silent
        } else if env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty()) || term == "dumb" {
            Mode::Stencil
        } else if cli.or(Some(configured.as_str())) != Some("ansi")
            && (stderr_tty || cli.or(Some(configured.as_str())) == Some("live"))
        {
            Mode::Live
        } else {
            Mode::Stream
        };
        let light_terminal = stderr_tty
            && env::var("COLORFGBG").ok().is_some_and(|value| {
                value
                    .rsplit(';')
                    .next()
                    .and_then(|index| index.parse::<u8>().ok())
                    .is_some_and(|index| index >= 7 && index != 8)
            });
        let dawn = env::var("VESPER_THEME").as_deref() == Ok("dawn") || light_terminal;
        let color_depth = if stderr_tty && matches!(term.as_str(), "linux" | "xterm-color") {
            ColorDepth::Basic
        } else if stderr_tty
            && !matches!(env::var("COLORTERM").as_deref(), Ok("truecolor" | "24bit"))
        {
            ColorDepth::Indexed
        } else {
            ColorDepth::TrueColor
        };
        Self {
            presenter: Presenter {
                mode,
                dawn,
                color_depth,
                ..Default::default()
            },
            #[cfg(unix)]
            _interrupt: (mode == Mode::Live).then(interrupt::Cleanup::install),
        }
    }

    pub fn enabled(&self) -> bool {
        self.presenter.mode != Mode::Silent
    }

    pub fn diagnostic_dawn(&self) -> Option<bool> {
        (matches!(self.presenter.mode, Mode::Stream | Mode::Live)
            && self.presenter.color_depth == ColorDepth::TrueColor)
            .then_some(self.presenter.dawn)
    }

    pub fn park(&self) {
        self.presenter.hud.lock().unwrap().rows = 0;
    }

    pub fn start(&self) {
        self.presenter.render(START, 0, "", true);
    }

    pub fn phase(&self, phase: Phase) {
        self.presenter.render(phase as u64, 0, "", true);
    }

    pub fn no_optimization(&self) {
        self.presenter.render(NO_OPTIMIZATION, 0, "", true);
    }

    pub fn metric(&self, phase: Phase, count: u64, units: &str) {
        self.presenter.render(phase as u64, count, units, true);
    }

    pub fn artifact(&self, path: &std::path::Path) {
        if self.enabled()
            && let Ok(metadata) = path.metadata()
        {
            self.metric(Phase::Link, metadata.len(), "artifact bytes");
        }
    }

    pub fn finish(&self, success: bool) {
        // The build result is already on stdout. That stream can share a
        // terminal with stderr, so start the final card at the current cursor.
        self.park();
        self.presenter
            .render(if success { COMPLETE } else { FAILED }, 0, "", true);
    }

    pub fn watch_workers<T>(&self, build: impl FnOnce() -> T) -> T {
        if !self.enabled() {
            return build();
        }
        let presenter = self.presenter.clone();
        let live = presenter.mode == Mode::Live;
        let totals = Arc::new(Mutex::new((0_u64, 0_u64)));
        let observed = Arc::clone(&totals);
        let result = vesper::native::with_worker_progress(
            live,
            move |workers, finished| {
                let compiled: u64 = workers
                    .iter()
                    .map(|worker| u64::from(worker.completed))
                    .sum();
                let hits: u64 = workers
                    .iter()
                    .map(|worker| u64::from(worker.cache_hits.min(worker.completed)))
                    .sum();
                let mut counts = observed.lock().unwrap();
                if finished {
                    counts.0 += compiled;
                    counts.1 += hits;
                } else if !workers.is_empty() {
                    let positions = workers
                        .iter()
                        .map(|worker| {
                            if worker.function == 0 {
                                "-".into()
                            } else {
                                worker.function.to_string()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    let jobs = counts.0 + compiled;
                    let hits = counts.1 + hits;
                    let label = format!("functions   {hits}/{jobs} CAS   [{positions}]");
                    presenter.render(Phase::Codegen as u64, jobs, &label, false);
                }
            },
            build,
        );
        let (compiled, hits) = *totals.lock().unwrap();
        if compiled != 0 {
            self.metric(Phase::Codegen, compiled, "emitted functions");
            self.metric(
                Phase::Codegen,
                hits,
                &format!("CAS hits / {compiled} functions"),
            );
        }
        result
    }
}

impl Presenter {
    fn render(&self, event: u64, count: u64, units: &str, persist_metric: bool) {
        if self.mode == Mode::Silent {
            return;
        }
        let columns = if self.mode == Mode::Live {
            terminal_columns()
        } else {
            DEFAULT_COLUMNS
        };
        let mut hud = self.hud.lock().unwrap();
        if hud.columns != columns {
            // A terminal resize may have reflowed the preceding frame.
            hud.columns = columns;
            hud.rows = 0;
        }
        let frame = RENDER_RUNTIME.with(|slot| {
            let mut slot = slot.borrow_mut();
            let runtime = slot.as_mut()?;
            let word = |value| Value::UInt(value, WORD_BITS);
            runtime
                .run(
                    "render_reference",
                    vec![
                        word(event),
                        word(self.mode as u64),
                        word(self.color_depth as u64),
                        Value::Bool(self.dawn),
                        word(columns as u64),
                        word(count),
                        Value::String(units.into()),
                        word(hud.rows),
                        word(hud.seen),
                        word(hud.latest),
                        Value::Bool(hud.exports),
                        Value::String(hud.details.clone()),
                        Value::String(hud.last.clone()),
                        Value::Bool(persist_metric),
                    ],
                )
                .ok()
        });
        let Some(Value::Tuple(output)) = frame else {
            return;
        };
        let Ok(
            [
                Value::String(frame),
                Value::UInt(rows, _),
                Value::UInt(seen, _),
                Value::UInt(latest, _),
                Value::Bool(exports),
                Value::String(details),
                Value::String(last),
            ],
        ) = <Vec<Value> as TryInto<[Value; 7]>>::try_into(output)
        else {
            return;
        };
        hud.seen = seen;
        hud.latest = latest;
        hud.exports = exports;
        hud.details = details;
        hud.last = last;
        hud.rows = if io::stderr().lock().write_all(frame.as_bytes()).is_ok() {
            rows
        } else {
            0
        };
    }
}

#[cfg(unix)]
mod interrupt {
    const EXIT_SIGNALS: [libc::c_int; 2] = [libc::SIGINT, libc::SIGTERM];
    const CLEAR_PROGRESS: &[u8] = b"\x1b[?2026l\x1b]9;4;0\x07\x1b[?25h";

    pub(super) struct Cleanup {
        previous: Vec<(libc::c_int, libc::sigaction)>,
    }

    impl Cleanup {
        pub(super) fn install() -> Self {
            let mut previous = Vec::with_capacity(EXIT_SIGNALS.len());
            for signal in EXIT_SIGNALS {
                // A null action queries the installed disposition. Preserve
                // inherited ignores and any existing handlers.
                let mut old = std::mem::MaybeUninit::<libc::sigaction>::uninit();
                if unsafe { libc::sigaction(signal, std::ptr::null(), old.as_mut_ptr()) } != 0 {
                    continue;
                }
                let old = unsafe { old.assume_init() };
                if old.sa_sigaction != libc::SIG_DFL {
                    continue;
                }
                let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
                action.sa_sigaction = clear_and_raise as *const () as libc::sighandler_t;
                action.sa_flags = libc::SA_RESETHAND;
                unsafe { libc::sigemptyset(&mut action.sa_mask) };
                if unsafe { libc::sigaction(signal, &action, std::ptr::null_mut()) } == 0 {
                    previous.push((signal, old));
                }
            }
            Self { previous }
        }
    }

    impl Drop for Cleanup {
        fn drop(&mut self) {
            for (signal, old) in &self.previous {
                unsafe { libc::sigaction(*signal, old, std::ptr::null_mut()) };
            }
        }
    }

    extern "C" fn clear_and_raise(signal: libc::c_int) {
        // Both calls are async-signal-safe. SA_RESETHAND restores the default
        // disposition before the handler runs, preserving signal termination.
        unsafe {
            libc::write(
                libc::STDERR_FILENO,
                CLEAR_PROGRESS.as_ptr().cast(),
                CLEAR_PROGRESS.len(),
            );
            libc::raise(signal);
        }
    }
}

fn terminal_columns() -> usize {
    #[cfg(unix)]
    {
        let mut size = std::mem::MaybeUninit::<libc::winsize>::uninit();
        // TIOCGWINSZ writes a winsize to the supplied pointer on success.
        if unsafe { libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, size.as_mut_ptr()) } == 0 {
            let columns = usize::from(unsafe { size.assume_init() }.ws_col);
            if columns > 0 {
                return columns;
            }
        }
    }
    env::var("COLUMNS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|&width| width > 0)
        .unwrap_or(DEFAULT_COLUMNS)
}
