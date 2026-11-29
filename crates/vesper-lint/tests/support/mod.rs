//! Shared by tests/differential.rs and examples/abba.rs: checked facts of
//! repository sources (`checked_source` in src/tooling/lint.rs, asked of the
//! shipped compiler as a process: `vesper tool-facts lint`, #2838), the
//! conversion of the seed's fact types to this crate's, and a small
//! deterministic generator.
#![allow(dead_code)]

use lint_seed as seed;
use std::path::{Path, PathBuf};

/// The repository root.
pub fn root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    if manifest.join("../../Cargo.toml").is_file() {
        manifest.join("../..")
    } else if Path::new("../../packages").is_dir() {
        PathBuf::from("../..")
    } else {
        PathBuf::from(".")
    }
}

/// Every file under the repository with extension `ext`, sorted, skipping
/// build output and VCS directories.
pub fn files(ext: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if path.is_dir() {
                if !name.starts_with('.')
                    && !name.starts_with("bazel-")
                    && name != "target"
                    && name != "node_modules"
                {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|e| e == ext) {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// The checked facts of `source`, as `checked_source` builds them, or
/// Where [`compiler`] looks first: the `vesper` that answers.
pub const COMPILER_ENV: &str = "VESPER_COMPILER";
/// Where it looks next: the compiler the port harness builds ports with
/// (`vesper_port_harness::COMPILER_ENV`, not a dependency of this test).
const PORT_COMPILER_ENV: &str = "VESPER_PORT_COMPILER";

/// The facts kind of `vesper tool-facts` (src/tool_facts_lint.rs).
const FACTS_KIND: &str = "lint";

/// The compiler that builds the checked facts, as a process (#2838):
/// [`COMPILER_ENV`], else [`PORT_COMPILER_ENV`], else the port harness's
/// build of the repository compiler
/// (`target/vesper-port-compiler/<host>/port-compiler`), else `target/debug/vesper`.
/// Bazel sets the variable.
pub fn compiler() -> Option<PathBuf> {
    if let Some(path) =
        std::env::var_os(COMPILER_ENV).or_else(|| std::env::var_os(PORT_COMPILER_ENV))
    {
        let path = PathBuf::from(path);
        return Some(std::fs::canonicalize(&path).unwrap_or(path));
    }
    assert!(
        std::env::var_os("TEST_SRCDIR").is_none(),
        "{COMPILER_ENV} must be set under Bazel"
    );
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(|dir| root().join(dir))
        .unwrap_or_else(|| root().join("target"));
    let exe = format!("vesper{}", std::env::consts::EXE_SUFFIX);
    let harness = std::fs::read_dir(target.join("vesper-port-compiler"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|host| host.path().join("port-compiler").join(&exe));
    harness
        .chain([target.join("debug").join(&exe)])
        .find(|path| path.is_file())
}

/// [`compiler`], or a panic that says how to provide one.
fn required_compiler() -> PathBuf {
    compiler().unwrap_or_else(|| {
        panic!("no compiler: set {COMPILER_ENV} or build one (`cargo build --bin vesper`)")
    })
}

/// The checked facts of each file, as `vesper lint` builds them (one
/// compiler call for all of them), or `None` for a file that does not parse
/// or check.
pub fn facts_of(paths: &[PathBuf]) -> Vec<Option<seed::CheckedProgram>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let scratch = std::env::temp_dir().join(format!(
        "vesper-lint-facts-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&scratch).expect("scratch directory");
    let list = scratch.join("sources.txt");
    let out = scratch.join("facts.json");
    let names: Vec<String> = paths
        .iter()
        .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()))
        .map(|p| p.display().to_string())
        .collect();
    std::fs::write(&list, names.join("\n")).expect("write the source list");
    let compiler = required_compiler();
    let status = std::process::Command::new(&compiler)
        .args(["tool-facts", FACTS_KIND, "--source"])
        .arg(&list)
        .arg("--out")
        .arg(&out)
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap_or_else(|e| panic!("{}: {e}", compiler.display()));
    assert!(
        status.success(),
        "{} tool-facts lint: {status}",
        compiler.display()
    );
    let bytes = std::fs::read(&out).expect("read the facts");
    let _ = std::fs::remove_dir_all(&scratch);
    // Expression trees nest deeper than serde_json's default limit, and
    // reading them recurses once per level: one thread with a large stack.
    let document = std::thread::Builder::new()
        .stack_size(DECODE_STACK_BYTES)
        .spawn(move || {
            let mut reader = serde_json::Deserializer::from_slice(&bytes);
            reader.disable_recursion_limit();
            <FactsDocument as serde::Deserialize>::deserialize(&mut reader)
        })
        .expect("decoder thread")
        .join()
        .expect("decoder thread panicked")
        .expect("facts JSON");
    if let Some(error) = document.error {
        panic!("{} tool-facts lint: {error}", compiler.display());
    }
    assert_eq!(
        document.programs.len(),
        paths.len(),
        "one answer per source"
    );
    document.programs.into_iter().map(|p| p.facts).collect()
}

/// The stack of the thread that decodes the facts document.
const DECODE_STACK_BYTES: usize = 512 * 1024 * 1024;

/// What `vesper tool-facts lint` writes (src/tool_facts_lint.rs).
#[derive(serde::Deserialize)]
struct FactsDocument {
    #[serde(default)]
    programs: Vec<ProgramFacts>,
    error: Option<String>,
}

/// One source's answer: its facts, or (without them) why it has none.
#[derive(serde::Deserialize)]
struct ProgramFacts {
    facts: Option<seed::CheckedProgram>,
}

/// The checked facts of `source`, as `vesper lint` builds them, or `None`
/// when it does not parse or check.
pub fn facts(source: &str) -> Option<seed::CheckedProgram> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "vesper-lint-source-{}-{}.ves",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, source).expect("write the source");
    let facts = facts_of(std::slice::from_ref(&path)).pop().flatten();
    let _ = std::fs::remove_file(&path);
    facts
}

/// The same program as this crate's fact types.
pub fn to_port(p: &seed::CheckedProgram) -> vesper_lint::CheckedProgram {
    vesper_lint::CheckedProgram {
        functions: p
            .functions
            .iter()
            .map(|(name, f)| {
                (
                    name.clone(),
                    vesper_lint::FunctionFacts {
                        declaration: f.declaration.clone(),
                        actions: f
                            .actions
                            .iter()
                            .map(|a| match a {
                                seed::Action::Perform(e) => vesper_lint::Action::Perform(e.clone()),
                                seed::Action::Call {
                                    callee,
                                    substitutions,
                                } => vesper_lint::Action::Call {
                                    callee: callee.clone(),
                                    substitutions: substitutions.clone(),
                                },
                                seed::Action::Access {
                                    root,
                                    path,
                                    pass,
                                    moves_noncopy,
                                } => vesper_lint::Action::Access {
                                    root: root.clone(),
                                    path: path.clone(),
                                    pass: *pass,
                                    moves_noncopy: *moves_noncopy,
                                },
                                seed::Action::Opaque(r) => vesper_lint::Action::Opaque(r.clone()),
                            })
                            .collect(),
                        parameters: f
                            .parameters
                            .iter()
                            .map(|p| vesper_lint::ParameterFacts {
                                parameter: p.parameter.clone(),
                                struct_fields: p.struct_fields.clone(),
                            })
                            .collect(),
                        source_owned: f.source_owned,
                    },
                )
            })
            .collect(),
    }
}

/// Every source program of the repository corpus: (path, facts) of each
/// `.ves` file up to `max_bytes` that checks as one module.
pub fn corpus(max_bytes: u64) -> Vec<(PathBuf, seed::CheckedProgram)> {
    let paths: Vec<PathBuf> = files("ves")
        .into_iter()
        .filter(|path| std::fs::metadata(path).is_ok_and(|m| m.len() <= max_bytes))
        .collect();
    let facts = facts_of(&paths);
    paths
        .into_iter()
        .zip(facts)
        .filter_map(|(path, facts)| Some((path, facts?)))
        .collect()
}

/// xorshift64*.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }
    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }
}
