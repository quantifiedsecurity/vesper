//! The Stage 2 gate's harness: Stage 2 components run in process under
//! Wasmtime with WASI 0.2 (the pinned CLI also runs them), and the bootstrap
//! chain from the committed seed (`bootstrap/stage2-seed/stage2.wasm`).
//!
//! Nothing here links the Rust compiler: the seed is the only compiler the
//! gate starts from.
#![allow(dead_code)]

pub mod cli;
pub mod packages;
pub mod programs;

use std::path::{Path, PathBuf};

/// The interface whose `main` a Stage 2 component exports
/// (packages/vesper-wit-component).
pub const ENTRY_INTERFACE: &str = "vesper:program/entry@0.1.0";
/// The preamble of a WebAssembly component (layer 1, version 0x0d).
pub const COMPONENT_HEADER: &[u8] = b"\0asm\x0d\x00\x01\x00";
/// The preamble of a core WebAssembly module (version 1).
pub const CORE_MODULE_HEADER: &[u8] = b"\0asm\x01\x00\x00\x00";
/// The committed seed, relative to the repository.
pub const SEED: &str = "bootstrap/stage2-seed/stage2.wasm";
/// How a Git LFS pointer file starts (the seed is stored in LFS).
const LFS_POINTER: &[u8] = b"version https://git-lfs";
/// The package Stage 2 is built from, relative to the repository.
pub const STAGE2_PACKAGE: &str = "packages/vesper-stage2";

/// The `wasmtime` CLI version `tools/bazel/wasmtime.bzl` pins (`wasmtime = "51"`
/// in Cargo.toml); the gate refuses any other hermetic or `WASMTIME_BIN` CLI.
pub const PINNED_WASMTIME_VERSION: &str = "51.0.1";
/// Wasmtime fuel of a run that sets none.
const DEFAULT_FUEL: u64 = 200_000_000;
/// The stack of the thread a Stage 2 build runs on.
const STAGE2_STACK_BYTES: usize = 16 * 1024 * 1024;
const MIB: usize = 1024 * 1024;
/// The environment variable that sizes a built program's heap, and the
/// 64-bit heap (16 GiB) that BUILD.bazel's STAGE2_WIDE_HEAP_PAGES gives
/// `//:stage2_compiler`.
const HEAP_PAGES_ENV: &str = "VESPER_STAGE2_HEAP_PAGES";
pub const WIDE_HEAP_PAGES: &str = "262144";
const WASM_PAGE_BYTES: usize = 65536;
/// Address space reserved per linear memory on 64-bit hosts, matching
/// `crates/vesper-port-harness/src/stage2.rs` and `tools/bazel/stage2_port_builder.bzl`.
/// Reserving virtual space commits no RAM and prevents Wasmtime from moving and
/// copying a growing 64-bit heap (which peaks at nearly 2x resident memory).
pub const MEMORY_RESERVATION_BYTES: u64 = 16 * 1024 * 1024 * 1024;
/// Optional directory for content-addressed Wasmtime compiled-component cache files.
pub const CACHE_DIR_ENV: &str = "VESPER_STAGE2_CACHE_DIR";
/// Optional path to a prebuilt self-hosted Stage 2 component (`.wasm`).
pub const PREBUILT_STAGE2_ENV: &str = "VESPER_STAGE2_PREBUILT_STAGE2";
/// Optional path to a prebuilt `@vesper/cli` component (`.wasm`).
pub const PREBUILT_CLI_ENV: &str = "VESPER_STAGE2_PREBUILT_CLI";
/// Optional positive integer overriding automatic parallel worker count.
pub const GATE_JOBS_ENV: &str = "VESPER_GATE_JOBS";
/// Package path and file names for shared CLI/Stage 2 builds.
const CLI_PACKAGE_PATH: &str = "packages/vesper-cli";
const STAGE2_A_NAME: &str = "stage2_a.wasm";
const STAGE2_B_NAME: &str = "stage2_b.wasm";
const CLI_WASM_NAME: &str = "vesper-cli.wasm";
const STAGE_SIDECAR_SUFFIX: &str = ".stage";
const SYMS_SIDECAR_SUFFIX: &str = ".syms";
/// Version tag mixed into the compiled-component cache key alongside config settings.
const CACHE_KEY_VERSION: &[u8] = b"vesper-stage2-gate-cwasm-v1";
const CACHE_FILE_SUFFIX: &str = ".gate.cwasm";
const CACHE_TMP_SUFFIX: &str = ".tmp";
/// Memory budgeting constants for automatic worker sizing.
const RESERVE_MEMORY_MIB: u64 = 3072;
const DEFAULT_MIB_PER_WORKER: u64 = 512;
const KIB_PER_MIB: u64 = 1024;
const MEMINFO_PATH: &str = "/proc/meminfo";
const MEM_AVAILABLE_PREFIX: &str = "MemAvailable:";

/// The repository root: the nearest ancestor that holds `packages/` and the
/// seed. Under Bazel `CARGO_MANIFEST_DIR` is `.` (tests start in their
/// package directory in the runfiles tree), so the search starts from its
/// absolute form.
pub fn repo() -> PathBuf {
    let dir = std::path::absolute(env!("CARGO_MANIFEST_DIR"))
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    dir.ancestors()
        .find(|d| d.join("packages").is_dir() && d.join(SEED).is_file())
        .map_or_else(|| dir.clone(), Path::to_path_buf)
}

#[derive(Default)]
pub struct MemLimiter {
    current_bytes: usize,
    peak_bytes: usize,
    grow_calls: usize,
    failed_grow: Option<(usize, usize, Option<usize>)>,
}

impl wasmtime::ResourceLimiter for MemLimiter {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        self.grow_calls += 1;
        if maximum.is_some_and(|m| desired > m) {
            self.failed_grow = Some((current, desired, maximum));
            return Ok(false);
        }
        self.current_bytes = desired;
        if desired > self.peak_bytes {
            self.peak_bytes = desired;
        }
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(maximum.is_none_or(|m| desired <= m))
    }
}

pub struct WasiHost {
    ctx: wasmtime_wasi::WasiCtx,
    table: wasmtime::component::ResourceTable,
    limiter: MemLimiter,
    /// Per-Store state for the denied `vesper:run/foreign` handshake stub.
    foreign_served: bool,
}
impl wasmtime_wasi::WasiView for WasiHost {
    fn ctx(&mut self) -> wasmtime_wasi::WasiCtxView<'_> {
        wasmtime_wasi::WasiCtxView {
            ctx: &mut self.ctx,
            table: &mut self.table,
        }
    }
}

/// What the WASI context of a run gives the program.
#[derive(Default)]
pub struct Ctx {
    pub args: Vec<&'static str>,
    pub env: Vec<(&'static str, &'static str)>,
    /// (host directory, guest name)
    pub dirs: Vec<(PathBuf, String)>,
    /// Wasmtime fuel, 200 million by default.
    pub fuel: Option<u64>,
    /// Optional host path prefix matching the guest output `.wasm` path for `.stage`/`.err.txt` diagnostics.
    pub diag_base: Option<PathBuf>,
    /// Optional `<func_idx> <name>` map file for symbolizing `<wasm function N>` traps.
    pub syms_file: Option<PathBuf>,
}

pub fn sidecar_path(base: &Path, suffix: &str) -> PathBuf {
    let mut s = base.as_os_str().to_os_string();
    s.push(suffix);
    PathBuf::from(s)
}

pub fn remove_stage2_sidecars(base: &Path) {
    for suffix in ["", ".err.txt", ".stage", ".syms"] {
        let _ = std::fs::remove_file(sidecar_path(base, suffix));
    }
}

pub fn demangle_vesper_sym(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'_' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'_' if i > 0 => {
                    out.push_str("::");
                    i += 2;
                    continue;
                }
                b'1' => {
                    out.push('_');
                    i += 2;
                    continue;
                }
                b'2' => {
                    out.push('-');
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

pub fn load_syms(path: &Path) -> std::collections::HashMap<u32, String> {
    let mut map = std::collections::HashMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return map;
    };
    for line in text.lines() {
        if let Some((idx, name)) = line.split_once(' ')
            && let Ok(n) = idx.parse::<u32>()
        {
            map.insert(n, demangle_vesper_sym(name));
        }
    }
    map
}

pub fn symbolize_backtrace(raw: &str, syms: &std::collections::HashMap<u32, String>) -> String {
    if syms.is_empty() {
        return raw.to_string();
    }
    let marker = "<wasm function ";
    let mut out = String::with_capacity(raw.len() + 256);
    let mut rest = raw;
    while let Some(pos) = rest.find(marker) {
        out.push_str(&rest[..pos + marker.len()]);
        let after = &rest[pos + marker.len()..];
        if let Some(end) = after.find('>')
            && let Ok(idx) = after[..end].parse::<u32>()
        {
            out.push_str(&after[..end]);
            if let Some(name) = syms.get(&idx) {
                out.push_str(" (");
                out.push_str(name);
                out.push(')');
            }
            out.push('>');
            rest = &after[end + 1..];
        } else {
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

pub fn read_stage2_sidecar_notes(base: &Path) -> String {
    let mut notes = String::new();
    if let Ok(stage) = std::fs::read_to_string(sidecar_path(base, ".stage")) {
        let trimmed = stage.trim();
        if !trimmed.is_empty() {
            notes.push_str(&format!(
                "\n  stages:\n    {}",
                trimmed.replace('\n', "\n    ")
            ));
        }
    }
    if let Ok(err) = std::fs::read_to_string(sidecar_path(base, ".err.txt")) {
        let trimmed = err.trim();
        if !trimmed.is_empty() {
            notes.push_str(&format!(
                "\n  stage2_diag:\n    {}",
                trimmed.replace('\n', "\n    ")
            ));
        }
    }
    notes
}

/// Stage 2's exit statuses (packages/vesper-stage2/src/lib.ves): the CLI
/// argument errors, and `kind * STATUS_KIND_SCALE + detail` otherwise.
const STATUS_ARGUMENT_ERRORS: std::ops::RangeInclusive<u64> = 10..=12;
const STATUS_KIND_SCALE: u64 = 1_000_000;
const STATUS_LOAD: u64 = 1;
const STATUS_FRONTEND: u64 = 2;
const STATUS_BACKEND: u64 = 3;
const STATUS_WRITE: u64 = 4;

pub fn format_stage2_error(label: &str, got: u64, base: Option<&Path>) -> String {
    let kind_desc = if STATUS_ARGUMENT_ERRORS.contains(&got) {
        format!("CLI argument error (code={got})")
    } else {
        let code = got / STATUS_KIND_SCALE;
        let val = got % STATUS_KIND_SCALE;
        match code {
            STATUS_LOAD => format!("load_package_graph failed (code={code}, detail={val})"),
            STATUS_FRONTEND => format!("front end failed (code={code}, detail={val})"),
            STATUS_BACKEND => format!("wasm-backend WErr failed at site={val} (code={code})"),
            STATUS_WRITE => format!("IoError writing core wasm (code={code}, detail={val})"),
            _ => format!("unexpected stage2 status code={code} val={val}"),
        }
    };
    let notes = base.map(read_stage2_sidecar_notes).unwrap_or_default();
    format!("{label} returned {got} [{kind_desc}]{notes}")
}

pub fn wasmtime_cli_bin() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("WASMTIME_BIN") {
        let path = PathBuf::from(p);
        assert!(
            path.is_file(),
            "WASMTIME_BIN does not point to a file: {}",
            path.display()
        );
        return Some(path);
    }
    let exe = if cfg!(windows) {
        "wasmtime.exe"
    } else {
        "wasmtime"
    };
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let cand = dir.join(exe);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    if std::env::var_os("TEST_SRCDIR").is_some() {
        panic!("hermetic @wasmtime//:wasmtime CLI binary `{exe}` missing from Bazel PATH");
    }
    None
}

pub fn precompile_stage2_wasmtime_cli(cli: &Path, stage2_wasm: &Path, out_cwasm: &Path) {
    let _ = std::fs::remove_file(out_cwasm);
    let comp = std::process::Command::new(cli)
        .arg("compile")
        .arg(stage2_wasm)
        .arg("-o")
        .arg(out_cwasm)
        .output()
        .expect("run wasmtime compile");
    assert!(
        comp.status.success(),
        "wasmtime compile failed (status={}):\nstdout={}\nstderr={}",
        comp.status,
        String::from_utf8_lossy(&comp.stdout),
        String::from_utf8_lossy(&comp.stderr),
    );
}

pub fn run_stage2_wasmtime_cli(
    cli: &Path,
    stage2_artifact: &Path,
    allow_precompiled: bool,
    workspace_dir: &Path,
    out_dir: &Path,
    pkg_dir: &str,
    out_wasm: &Path,
) {
    run_stage2_wasmtime_cli_with_heap(
        cli,
        stage2_artifact,
        allow_precompiled,
        workspace_dir,
        out_dir,
        pkg_dir,
        out_wasm,
        None,
    );
}

/// [`run_stage2_wasmtime_cli`], giving the built program a heap of
/// `heap_pages` Wasm pages (`VESPER_STAGE2_HEAP_PAGES`). A compiler's heap is
/// fixed when it is built, so the CLI fixed point builds Stage 2 with the
/// [`WIDE_HEAP_PAGES`] that [`Compiler::next`] gives each stage of the chain.
#[allow(clippy::too_many_arguments)]
pub fn run_stage2_wasmtime_cli_with_heap(
    cli: &Path,
    stage2_artifact: &Path,
    allow_precompiled: bool,
    workspace_dir: &Path,
    out_dir: &Path,
    pkg_dir: &str,
    out_wasm: &Path,
    heap_pages: Option<&str>,
) {
    let ver = std::process::Command::new(cli)
        .arg("--version")
        .output()
        .expect("run wasmtime --version");
    assert!(
        ver.status.success(),
        "wasmtime --version failed: {}",
        String::from_utf8_lossy(&ver.stderr)
    );
    let ver_str = String::from_utf8_lossy(&ver.stdout);
    assert!(
        ver_str.contains("wasmtime "),
        "unexpected wasmtime --version output: {ver_str}"
    );
    if std::env::var_os("TEST_SRCDIR").is_some() || std::env::var_os("WASMTIME_BIN").is_some() {
        assert!(
            ver_str.contains(PINNED_WASMTIME_VERSION),
            "expected pinned wasmtime {PINNED_WASMTIME_VERSION} CLI, got: {ver_str}"
        );
    }

    remove_stage2_sidecars(out_wasm);
    let out_name = out_wasm
        .file_name()
        .expect("out filename")
        .to_string_lossy()
        .into_owned();
    let mut cmd = std::process::Command::new(cli);
    cmd.arg("run");
    if allow_precompiled {
        cmd.arg("--allow-precompiled");
    }
    let exec = cmd
        .arg("--dir")
        .arg(format!("{}::.", workspace_dir.display()))
        .arg("--dir")
        .arg(format!("{}::/out", out_dir.display()))
        .args(["--env", "VESPER_STAGE2_SYMS=1"])
        .args(
            heap_pages
                .map(|pages| ["--env".to_string(), format!("{HEAP_PAGES_ENV}={pages}")])
                .into_iter()
                .flatten(),
        )
        .args(["--argv0", "stage2"])
        .arg(stage2_artifact)
        .args([pkg_dir, &format!("/out/{out_name}"), "main"])
        .output()
        .expect("run stage2 under wasmtime CLI");
    let notes = read_stage2_sidecar_notes(out_wasm);
    assert!(
        exec.status.success(),
        "wasmtime CLI stage2 failed (status={}):\nstdout={}\nstderr={}{notes}",
        exec.status,
        String::from_utf8_lossy(&exec.stdout),
        String::from_utf8_lossy(&exec.stderr),
    );
    let err_txt = std::fs::read_to_string(sidecar_path(out_wasm, ".err.txt")).unwrap_or_default();
    assert!(
        err_txt.trim().is_empty(),
        "stage2 under wasmtime CLI reported error:{notes}"
    );
}

/// Precompiled Wasmtime component + WASI linker reused across repeated calls.
/// Imports of components the gate does not compose in: the Cranelift
/// component (`vesper:cranelift/vcl`, including `doc --wcsd-stack`) and the
/// receipt checker (`vesper:certificate/kernel`, which only `verify`
/// reaches). Each function of them is defined as a trap.
const UNCOMPOSED_IMPORTS: &[&str] = &[
    "vesper:cranelift/",
    "vesper:certificate/",
    FOREIGN_IMPORT_PREFIX,
];

/// The native-library host import (#8174). The gate provides no libraries:
/// it answers like `tools/foreign-denied`, whose `hello` says "allowed 0", so
/// a `.vsys` run declines with the refusal text a stock host gets.
const FOREIGN_IMPORT_PREFIX: &str = "vesper:run/foreign";
/// The length of the denied `hello` reply: status u32, version u32, allowed u8.
const DENIED_HELLO_BYTES: u32 = 9;
/// The first reply word of the denied `hello`: status 0, version 1.
const DENIED_HELLO_FIRST_WORD: u64 = 1 << 32;
const FOREIGN_EXCHANGE: &str = "exchange";
const FOREIGN_NEXT: &str = "next";

/// Defines every function of the component's [`UNCOMPOSED_IMPORTS`] as a
/// trap, so a component that imports them still instantiates.
pub fn stub_uncomposed_imports(
    engine: &wasmtime::Engine,
    component: &wasmtime::component::Component,
    linker: &mut wasmtime::component::Linker<WasiHost>,
) -> Result<(), String> {
    use wasmtime::component::types::ComponentItem;
    let ty = component.component_type();
    for (name, item) in ty.imports(engine) {
        let ComponentItem::ComponentInstance(instance) = item.ty else {
            continue;
        };
        if !UNCOMPOSED_IMPORTS.iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let mut scope = linker.instance(name).map_err(|e| format!("{e:?}"))?;
        for (export, export_item) in instance.exports(engine) {
            if name.starts_with(FOREIGN_IMPORT_PREFIX) && export == FOREIGN_EXCHANGE {
                scope
                    .func_new(export, move |mut store, _, _, results| {
                        store.data_mut().foreign_served = false;
                        results[0] = wasmtime::component::Val::U32(DENIED_HELLO_BYTES);
                        Ok(())
                    })
                    .map_err(|e| format!("{e:?}"))?;
                continue;
            }
            if name.starts_with(FOREIGN_IMPORT_PREFIX) && export == FOREIGN_NEXT {
                scope
                    .func_new(export, move |mut store, _, _, results| {
                        let again = std::mem::replace(&mut store.data_mut().foreign_served, true);
                        let word = if again { 0 } else { DENIED_HELLO_FIRST_WORD };
                        results[0] = wasmtime::component::Val::U64(word);
                        Ok(())
                    })
                    .map_err(|e| format!("{e:?}"))?;
                continue;
            }
            if let ComponentItem::ComponentFunc(_) = export_item.ty {
                let what = format!("{name}#{export} is not composed in");
                scope
                    .func_new(export, move |_, _, _, _| {
                        Err(wasmtime::Error::msg(what.clone()))
                    })
                    .map_err(|e| format!("{e:?}"))?;
            }
        }
    }
    Ok(())
}

fn engine_config() -> wasmtime::Config {
    let mut c = wasmtime::Config::new();
    c.wasm_component_model(true);
    c.consume_fuel(true);
    c.wasm_backtrace_details(wasmtime::WasmBacktraceDetails::Enable);
    #[cfg(target_pointer_width = "64")]
    c.memory_reservation(MEMORY_RESERVATION_BYTES);
    c
}

fn component_cache_path(cache_dir: &Path, component_bytes: &[u8]) -> PathBuf {
    let mut hasher = blake3::Hasher::new();
    hasher.update(CACHE_KEY_VERSION);
    hasher.update(PINNED_WASMTIME_VERSION.as_bytes());
    hasher.update(&MEMORY_RESERVATION_BYTES.to_le_bytes());
    hasher.update(component_bytes);
    let hash = hasher.finalize().to_hex();
    cache_dir.join(format!("{hash}{CACHE_FILE_SUFFIX}"))
}

fn compile_or_load_cached(
    engine: &wasmtime::Engine,
    component_bytes: &[u8],
) -> Result<wasmtime::component::Component, String> {
    use wasmtime::component::Component;
    let cache_path = std::env::var_os(CACHE_DIR_ENV)
        .filter(|v| !v.is_empty())
        .map(|dir| component_cache_path(Path::new(&dir), component_bytes));
    if let Some(ref path) = cache_path
        && path.is_file()
    {
        // SAFETY: cache files are written atomically by this exact binary
        // version, Wasmtime version, and Engine config (all hashed in the key).
        if let Ok(loaded) = unsafe { Component::deserialize_file(engine, path) } {
            return Ok(loaded);
        }
    }
    let compiled = Component::new(engine, component_bytes).map_err(|e| format!("load: {e:?}"))?;
    if let Some(ref path) = cache_path
        && let Ok(serialized) = compiled.serialize()
        && let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_ok()
    {
        let tmp = path.with_file_name(format!(
            "{}.{}.{}{CACHE_TMP_SUFFIX}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        if std::fs::write(&tmp, serialized).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
    Ok(compiled)
}

pub struct PreparedComponent {
    engine: wasmtime::Engine,
    instance_pre: wasmtime::component::InstancePre<WasiHost>,
    entry_main: Option<wasmtime::component::ComponentExportIndex>,
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<PreparedComponent>();
};

impl PreparedComponent {
    fn new(component_bytes: &[u8]) -> Result<Self, String> {
        use wasmtime::component::Linker;
        let engine = wasmtime::Engine::new(&engine_config()).expect("engine");
        let component = compile_or_load_cached(&engine, component_bytes)?;
        let mut linker = Linker::<WasiHost>::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| format!("{e:?}"))?;
        stub_uncomposed_imports(&engine, &component, &mut linker)?;
        let instance_pre = linker
            .instantiate_pre(&component)
            .map_err(|e| format!("instantiate_pre: {e:?}"))?;
        let entry_main = component
            .get_export_index(None, ENTRY_INTERFACE)
            .and_then(|iface| component.get_export_index(Some(&iface), "main"));
        Ok(Self {
            engine,
            instance_pre,
            entry_main,
        })
    }

    pub fn run(&self, ctx: &Ctx) -> Result<u64, String> {
        use wasmtime::component::Val;
        let mut b = wasmtime_wasi::WasiCtxBuilder::new();
        b.args(&ctx.args);
        for (k, v) in &ctx.env {
            b.env(k, v);
        }
        for (host, guest) in &ctx.dirs {
            b.preopened_dir(host, guest, wasmtime_wasi::FsPerms::ReadWrite)
                .map_err(|e| format!("preopen: {e:?}"))?;
        }
        let mut store = wasmtime::Store::new(
            &self.engine,
            WasiHost {
                ctx: b.build(),
                table: Default::default(),
                limiter: MemLimiter::default(),
                foreign_served: false,
            },
        );
        store.limiter(|h| &mut h.limiter);
        let fuel_budget = ctx.fuel.unwrap_or(DEFAULT_FUEL);
        store.set_fuel(fuel_budget).unwrap();
        let instance = self
            .instance_pre
            .instantiate(&mut store)
            .map_err(|e| format!("instantiate: {e:?}"))?;
        let main = match self.entry_main {
            Some(main) => main,
            None => {
                let iface = instance
                    .get_export_index(&mut store, None, ENTRY_INTERFACE)
                    .expect("entry interface");
                instance
                    .get_export_index(&mut store, Some(&iface), "main")
                    .expect("main export")
            }
        };
        let func = instance.get_func(&mut store, main).expect("main func");
        let mut results = vec![Val::Bool(false)];
        if let Err(e) = func.call(&mut store, &[], &mut results) {
            let fuel_left = store.get_fuel().unwrap_or(0);
            let fuel_used = fuel_budget.saturating_sub(fuel_left);
            let lim = &store.data().limiter;
            let cur_mib = lim.current_bytes / MIB;
            let peak_mib = lim.peak_bytes / MIB;
            let pages = lim.current_bytes / WASM_PAGE_BYTES;
            let max_pages = lim.peak_bytes / WASM_PAGE_BYTES;
            let syms = ctx.syms_file.as_deref().map(load_syms).unwrap_or_default();
            let bt = symbolize_backtrace(&format!("{e:?}"), &syms);
            let fail_grow = match lim.failed_grow {
                Some((cur, des, max)) => format!(
                    ", denied_grow=({} MiB -> {} MiB, max={})",
                    cur / MIB,
                    des / MIB,
                    max.map_or_else(|| "none".into(), |m| format!("{} MiB", m / MIB))
                ),
                None => String::new(),
            };
            let notes = ctx
                .diag_base
                .as_deref()
                .map(read_stage2_sidecar_notes)
                .unwrap_or_default();
            return Err(format!(
                "trap: {bt}\n  [wasm_stats: current={cur_mib} MiB ({pages} pages), peak={peak_mib} MiB ({max_pages} pages), grows={}, fuel_used={fuel_used}/{fuel_budget}{fail_grow}]{notes}",
                lim.grow_calls
            ));
        }
        match results.first() {
            Some(Val::U64(x)) => Ok(*x),
            other => Err(format!("result {other:?}")),
        }
    }
}

/// Run the nullary `main` returning `u64` under Wasmtime with WASI.
pub fn run(component: &[u8], ctx: &Ctx) -> Result<u64, String> {
    PreparedComponent::new(component)?.run(ctx)
}

/// A fresh empty directory for one run.
pub fn fresh(tag: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!(
        "vesper-stage2-gate-{}-{tag}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

/// Runs `f` on a thread with Stage 2's stack, propagating its panic.
pub fn with_large_stack<F>(f: F)
where
    F: FnOnce() + Send + 'static,
{
    std::thread::Builder::new()
        .stack_size(STAGE2_STACK_BYTES)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap_or_else(|e| std::panic::resume_unwind(e));
}

/// One Stage 2 compiler of the bootstrap chain, prepared to run.
pub struct Compiler {
    pub label: String,
    pub bytes: Vec<u8>,
    pub prepared: PreparedComponent,
    /// Its `<function index> <name>` map, for symbolizing traps (the seed has
    /// none).
    pub syms: Option<PathBuf>,
}

/// What a Stage 2 build writes.
#[derive(Clone, Copy, Debug)]
enum Output {
    /// A WASI 0.2 component (the default).
    Component,
    /// The bare core module (`VESPER_STAGE2_CORE`).
    Core,
}

impl Compiler {
    pub fn new(label: &str, bytes: Vec<u8>, syms: Option<PathBuf>) -> Compiler {
        let prepared =
            PreparedComponent::new(&bytes).unwrap_or_else(|e| panic!("prepare {label}: {e}"));
        Compiler {
            label: label.to_string(),
            bytes,
            prepared,
            syms,
        }
    }

    /// Runs Stage 2 with `args` (package, output and nothing else; the entry
    /// is `main`) with the repository at `.` and `/repo` and `dir` at
    /// `/out`; `out` is the host path of the output. Returns the component
    /// it wrote.
    pub fn build(&self, dir: &Path, args: &[&'static str], out: &Path) -> Result<Vec<u8>, String> {
        self.build_as(dir, args, out, Output::Component)
    }

    /// Like `build`, but writes the bare core module (`VESPER_STAGE2_CORE`),
    /// for hosts without the component model such as a browser.
    pub fn build_core(
        &self,
        dir: &Path,
        args: &[&'static str],
        out: &Path,
    ) -> Result<Vec<u8>, String> {
        self.build_as(dir, args, out, Output::Core)
    }

    /// Like `build`, giving the built program a 64-bit heap of
    /// [`WIDE_HEAP_PAGES`] pages, as `//:cli_wasm` has. A program on the
    /// default heap traps on a 4 GiB grow, which `check packages/<x>` over a
    /// large compiler package needs.
    pub fn build_wide(
        &self,
        dir: &Path,
        args: &[&'static str],
        out: &Path,
    ) -> Result<Vec<u8>, String> {
        self.build_with_heap(
            dir,
            args,
            out,
            Output::Component,
            Some(WIDE_HEAP_PAGES),
            false,
        )
    }

    pub fn build_wide_core(
        &self,
        dir: &Path,
        args: &[&'static str],
        out: &Path,
    ) -> Result<Vec<u8>, String> {
        self.build_with_heap(dir, args, out, Output::Core, Some(WIDE_HEAP_PAGES), false)
    }

    pub fn build_wide_preview3(
        &self,
        dir: &Path,
        args: &[&'static str],
        out: &Path,
    ) -> Result<Vec<u8>, String> {
        self.build_with_heap(
            dir,
            args,
            out,
            Output::Component,
            Some(WIDE_HEAP_PAGES),
            true,
        )
    }

    fn build_as(
        &self,
        dir: &Path,
        args: &[&'static str],
        out: &Path,
        output: Output,
    ) -> Result<Vec<u8>, String> {
        self.build_with_heap(dir, args, out, output, None, false)
    }

    /// `build_as`, giving the built program a heap of `heap_pages` Wasm
    /// pages (`VESPER_STAGE2_HEAP_PAGES`).
    fn build_with_heap(
        &self,
        dir: &Path,
        args: &[&'static str],
        out: &Path,
        output: Output,
        heap_pages: Option<&'static str>,
        preview3: bool,
    ) -> Result<Vec<u8>, String> {
        remove_stage2_sidecars(out);
        let mut argv = vec!["stage2"];
        argv.extend_from_slice(args);
        argv.push("main");
        let mut env = vec![("VESPER_STAGE2_SYMS", "1")];
        if preview3 {
            env.push(("VESPER_STAGE2_WASIP3", "1"));
        }
        if matches!(output, Output::Core) {
            env.push(("VESPER_STAGE2_CORE", "1"));
        }
        if let Some(pages) = heap_pages {
            env.push((HEAP_PAGES_ENV, pages));
        }
        let code = self
            .prepared
            .run(&Ctx {
                args: argv,
                env,
                dirs: vec![
                    (repo(), ".".into()),
                    (repo(), "/repo".into()),
                    (dir.to_path_buf(), "/out".into()),
                ],
                fuel: Some(u64::MAX),
                diag_base: Some(out.to_path_buf()),
                syms_file: self.syms.clone(),
            })
            .map_err(|e| format!("{} trapped: {e}", self.label))?;
        if code != 0 {
            return Err(format_stage2_error(&self.label, code, Some(out)));
        }
        let bytes = std::fs::read(out).unwrap_or_default();
        let header = match output {
            Output::Component => COMPONENT_HEADER,
            Output::Core => CORE_MODULE_HEADER,
        };
        if !bytes.starts_with(header) {
            return Err(format!(
                "{} wrote no {output:?} ({} bytes)",
                self.label,
                bytes.len()
            ));
        }
        Ok(bytes)
    }

    /// `@vesper/stage2` built by this compiler into `<dir>/<name>`, as the
    /// next compiler of the chain, with a heap of [`WIDE_HEAP_PAGES`] pages
    /// (Bazel's `//:stage2_compiler` has the same heap). A compiler's heap is
    /// fixed when it is built: a 4 GiB compiler cannot build today's sources
    /// once they outgrow 4 GiB, nor `@vesper/cli` (#7082).
    pub fn next(&self, dir: &Path, name: &'static str, label: &str) -> Compiler {
        let out = dir.join(name);
        let guest: &'static str = Box::leak(format!("/out/{name}").into_boxed_str());
        let bytes = self
            .build_wide(dir, &[STAGE2_PACKAGE, guest], &out)
            .unwrap_or_else(|e| panic!("{} building @vesper/stage2:\n{e}", self.label));
        Compiler::new(label, bytes, Some(sidecar_path(&out, ".syms")))
    }
}

/// The bootstrap chain: the committed seed builds stage A from today's
/// sources. A runs today's Stage 2 but was compiled by the seed's backend,
/// so its bytes equal the seed only while the seed is current. When they
/// differ, A builds B (today's Stage 2 compiled by itself) and B builds C,
/// and B == C is the fixed point. A stale seed is fine as long as it still
/// builds today's sources; `aspect bootstrap stage2 -- refresh-seed`
/// replaces it.
pub struct Chain {
    pub a: Compiler,
    /// `None` when the seed is current (A == seed, so A rebuilds itself).
    pub b: Option<Compiler>,
}

impl Chain {
    /// Stage 2 built by itself: B, or A when the seed is current.
    pub fn last(&self) -> &Compiler {
        self.b.as_ref().unwrap_or(&self.a)
    }
}

pub fn seed() -> Compiler {
    let path = repo().join(SEED);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    assert!(
        !bytes.starts_with(LFS_POINTER),
        "{} is a Git LFS pointer: run `git lfs pull` (or `aspect ci fetch-stage2-seed`)",
        path.display()
    );
    assert!(
        bytes.starts_with(COMPONENT_HEADER),
        "{} is not a component",
        path.display()
    );
    Compiler::new("seed", bytes, None)
}

/// Stage A: today's Stage 2 built by the committed seed.
pub fn stage_a(dir: &Path) -> Compiler {
    seed().next(dir, "stage2_a.wasm", "stage A (built by the seed)")
}

/// Stage A with the default heap (just under 4 GiB), built by the committed
/// seed into `<dir>/stage2_a_narrow.wasm`. [`Compiler::next`] gives every
/// stage of the chain the wide heap, which the frozen C runner `vwasm`
/// (bootstrap/seed) cannot load: it reports "multiple memories are not
/// supported".
pub fn narrow_stage_a(dir: &Path) -> Compiler {
    const NAME: &str = "stage2_a_narrow.wasm";
    let out = dir.join(NAME);
    let guest: &'static str = Box::leak(format!("/out/{NAME}").into_boxed_str());
    let label = "stage A, default heap (built by the seed)";
    let bytes = seed()
        .build(dir, &[STAGE2_PACKAGE, guest], &out)
        .unwrap_or_else(|e| panic!("{label} building @vesper/stage2:\n{e}"));
    Compiler::new(label, bytes, Some(sidecar_path(&out, ".syms")))
}

/// Builds the chain in `dir`; with a stale seed, checks B == C.
pub fn bootstrap(dir: &Path) -> Chain {
    let seed = seed();
    let a = seed.next(dir, "stage2_a.wasm", "stage A (built by the seed)");
    if a.bytes == seed.bytes {
        return Chain { a, b: None };
    }
    eprintln!(
        "note: the committed seed is stale ({} bytes; today's Stage 2 built by it is {} bytes); refresh it with `aspect bootstrap stage2 -- refresh-seed`",
        seed.bytes.len(),
        a.bytes.len()
    );
    let b = a.next(dir, "stage2_b.wasm", "stage B (built by A)");
    let c = b.next(dir, "stage2_c.wasm", "stage C (built by B)");
    assert!(
        b.bytes == c.bytes,
        "Stage 2 fixed point mismatch: stage B ({} bytes) != stage C ({} bytes)",
        b.bytes.len(),
        c.bytes.len()
    );
    Chain { a, b: Some(b) }
}

impl Compiler {
    /// Release the raw `.wasm` byte buffer once compiled into `prepared`.
    pub fn drop_raw_bytes(&mut self) {
        self.bytes.clear();
        self.bytes.shrink_to_fit();
    }
}

fn load_prebuilt_compiler(env_var: &str, label: &str) -> Option<(Compiler, PathBuf)> {
    let raw = std::env::var_os(env_var).filter(|v| !v.is_empty())?;
    let path = PathBuf::from(raw);
    let bytes =
        std::fs::read(&path).unwrap_or_else(|e| panic!("{env_var} read {}: {e}", path.display()));
    assert!(
        bytes.starts_with(COMPONENT_HEADER),
        "{env_var} ({}) is not a component",
        path.display()
    );
    let syms_path = sidecar_path(&path, SYMS_SIDECAR_SUFFIX);
    let syms = syms_path.is_file().then_some(syms_path);
    Some((Compiler::new(label, bytes, syms), path))
}

/// Returns the self-hosted Stage 2 compiler: loads `VESPER_STAGE2_PREBUILT_STAGE2`
/// when set; otherwise builds Stage A from the seed (skipping Stage B when the
/// seed is already current) and drops intermediate compilers promptly to cut peak RAM.
pub fn self_hosted_stage2(dir: &Path) -> Compiler {
    if let Some((compiler, _)) = load_prebuilt_compiler(PREBUILT_STAGE2_ENV, "stage2 (prebuilt)") {
        return compiler;
    }
    let seed_path = repo().join(SEED);
    let seed_bytes =
        std::fs::read(&seed_path).unwrap_or_else(|e| panic!("read {}: {e}", seed_path.display()));
    let seed_compiler = seed();
    let mut a = seed_compiler.next(dir, STAGE2_A_NAME, "stage A (built by the seed)");
    drop(seed_compiler);
    if a.bytes == seed_bytes {
        a.drop_raw_bytes();
        return a;
    }
    drop(seed_bytes);
    let mut b = a.next(dir, STAGE2_B_NAME, "stage B (built by A)");
    drop(a);
    b.drop_raw_bytes();
    b
}

/// Returns the compiled `@vesper/cli` compiler and its optional `.stage` log:
/// loads `VESPER_STAGE2_PREBUILT_CLI` when set; otherwise builds it with
/// [`self_hosted_stage2`], drops the Stage 2 compiler before compiling the CLI
/// component, and frees the raw CLI `.wasm` buffer afterward.
pub fn build_cli_compiler(dir: &Path, read_stage_log: bool) -> (Compiler, Option<String>) {
    if let Some((mut cli, path)) = load_prebuilt_compiler(PREBUILT_CLI_ENV, "vesper-cli (prebuilt)")
    {
        let stage_log = if read_stage_log {
            std::fs::read_to_string(sidecar_path(&path, STAGE_SIDECAR_SUFFIX)).ok()
        } else {
            None
        };
        cli.drop_raw_bytes();
        return (cli, stage_log);
    }
    let stage2 = self_hosted_stage2(dir);
    let out = dir.join(CLI_WASM_NAME);
    let bytes = stage2
        .build_wide(dir, &[CLI_PACKAGE_PATH, "/out/vesper-cli.wasm"], &out)
        .unwrap_or_else(|e| panic!("building {CLI_PACKAGE_PATH}:\n{e}"));
    drop(stage2);
    let stage_log = if read_stage_log {
        std::fs::read_to_string(sidecar_path(&out, STAGE_SIDECAR_SUFFIX)).ok()
    } else {
        None
    };
    let syms_path = sidecar_path(&out, SYMS_SIDECAR_SUFFIX);
    let syms = syms_path.is_file().then_some(syms_path);
    let mut cli = Compiler::new("vesper-cli", bytes, syms);
    cli.drop_raw_bytes();
    (cli, stage_log)
}

fn available_memory_mib() -> Option<u64> {
    let text = std::fs::read_to_string(MEMINFO_PATH).ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(MEM_AVAILABLE_PREFIX) {
            let kib: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kib / KIB_PER_MIB);
        }
    }
    None
}

/// Computes a safe parallel worker count honoring `VESPER_GATE_JOBS` when set,
/// otherwise sizing to available CPUs capped by Linux `MemAvailable` so heavy
/// concurrent runs do not OOM small runners while saturating large machines.
pub fn gate_worker_count(mib_per_worker: u64) -> usize {
    if let Ok(raw) = std::env::var(GATE_JOBS_ENV)
        && let Ok(n) = raw.trim().parse::<usize>()
        && n > 0
    {
        return n;
    }
    let cpus = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);
    let per_worker = if mib_per_worker > 0 {
        mib_per_worker
    } else {
        DEFAULT_MIB_PER_WORKER
    };
    let Some(avail_mib) = available_memory_mib() else {
        return cpus;
    };
    let by_mem = (avail_mib.saturating_sub(RESERVE_MEMORY_MIB) / per_worker).max(1) as usize;
    cpus.min(by_mem)
}

/// Runs `f(index, &items[index])` across up to `workers` scoped threads with
/// `STAGE2_STACK_BYTES` stacks using lock-free dynamic work stealing, returning
/// results in the exact original `0..items.len()` order.
pub fn run_parallel<T, R, F>(items: &[T], workers: usize, f: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(usize, &T) -> R + Sync,
{
    let total = items.len();
    if total == 0 {
        return Vec::new();
    }
    let threads = workers.max(1).min(total);
    if threads == 1 {
        return items
            .iter()
            .enumerate()
            .map(|(idx, item)| f(idx, item))
            .collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut batches: Vec<Vec<(usize, R)>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(threads);
        for _ in 0..threads {
            let next = &next;
            let f = &f;
            handles.push(
                std::thread::Builder::new()
                    .stack_size(STAGE2_STACK_BYTES)
                    .spawn_scoped(s, move || {
                        let mut local = Vec::new();
                        loop {
                            let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if idx >= total {
                                break;
                            }
                            local.push((idx, f(idx, &items[idx])));
                        }
                        local
                    })
                    .unwrap(),
            );
        }
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    let mut slots: Vec<Option<R>> = (0..total).map(|_| None).collect();
    for batch in batches.drain(..) {
        for (idx, value) in batch {
            slots[idx] = Some(value);
        }
    }
    slots
        .into_iter()
        .map(|slot| slot.expect("every parallel index completed"))
        .collect()
}
