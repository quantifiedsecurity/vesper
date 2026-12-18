//! Small programs and packages built by stage A (today's `@vesper/stage2`,
//! built by the committed seed) and run under Wasmtime. The answers the
//! tests pin are the Rust evaluator's and the native host's, recorded when
//! these tests moved here from the root package's tests/wasm_seed_*.rs
//! (#2904).
use super::packages::{build_compiler_package_probe, write_probe};
use super::{Compiler, Ctx, fresh, run, stage_a};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Stage A, built once per test binary.
pub fn shared_stage_a() -> &'static Compiler {
    static STAGE_A: OnceLock<Compiler> = OnceLock::new();
    STAGE_A.get_or_init(|| stage_a(&fresh("stage-a")))
}

/// One Stage 2 build at a time: each runs with up to 4 GiB of linear memory.
static BUILDS: Mutex<()> = Mutex::new(());

/// A package named `@vesper-test/<stem>` over the given `@vesper-std`
/// libraries (`fs`, `env`) and compiler packages (`@vesper/<name>`).
pub fn manifest(stem: &str, std_libs: &[&str], compiler_packages: &[&str]) -> String {
    let mut m = format!(
        "[package]\nname = \"@vesper-test/{stem}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n"
    );
    if std_libs.is_empty() && compiler_packages.is_empty() {
        return m;
    }
    m.push_str("\n[dependencies]\n");
    for lib in std_libs {
        m.push_str(&format!(
            "\"@vesper-std/{lib}\" = {{ version = \"^0.1\", path = \"/repo/packages/vesper-std/{lib}\" }}\n"
        ));
    }
    for name in compiler_packages {
        m.push_str(&format!(
            "\"@vesper/{name}\" = {{ version = \"^0.1\", path = \"/repo/packages/vesper-{name}\" }}\n"
        ));
    }
    m
}

/// Stage A's component for the package whose whole `src/lib.ves` is `src`.
pub fn build(stem: &str, manifest: &str, src: &str) -> Result<Vec<u8>, String> {
    let dir = fresh(stem);
    write_probe(&dir.join("wrap"), manifest, src);
    let built = {
        let _one = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
        build_compiler_package_probe(shared_stage_a(), &dir)
    };
    let _ = std::fs::remove_dir_all(&dir);
    built
}

/// Like `build`, using Stage A's memory64 layout for the generated program.
pub fn build_wide(stem: &str, manifest: &str, src: &str) -> Result<Vec<u8>, String> {
    let dir = fresh(stem);
    write_probe(&dir.join("wrap"), manifest, src);
    let built = {
        let _one = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
        shared_stage_a().build_wide(&dir, &["/out/wrap", "/out/out.wasm"], &dir.join("out.wasm"))
    };
    let _ = std::fs::remove_dir_all(&dir);
    built
}

/// Stage A's component for the package at `<dir>/wrap`, whose other
/// packages the caller wrote under `dir` too.
pub fn build_dir(dir: &Path) -> Result<Vec<u8>, String> {
    let _one = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    build_compiler_package_probe(shared_stage_a(), dir)
}

/// `main`'s answer as the evaluator displayed it: the number, or "trap".
pub fn answer(component: &[u8], ctx: &Ctx) -> String {
    match run(component, ctx) {
        Ok(v) => v.to_string(),
        Err(_) => "trap".into(),
    }
}

/// A fresh directory that a guest sees at its own absolute host path.
pub fn absolute_preopen(tag: &str) -> (PathBuf, Ctx) {
    let dir = fresh(tag);
    let ctx = Ctx {
        dirs: vec![(dir.clone(), guest_name(&dir))],
        ..Ctx::default()
    };
    (dir, ctx)
}

/// `dir` as an absolute POSIX guest path (leading `/` required by WASI preopens).
pub fn guest_name(dir: &Path) -> String {
    let s = dir.to_str().expect("utf-8 temp path").replace('\\', "/");
    if s.starts_with('/') {
        s
    } else {
        format!("/{s}")
    }
}
